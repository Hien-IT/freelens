/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The version-matched kubectl (`specs/010-main-kube-tools`, research R5 and
//! R6, contracts/kubectl.md), ported from `main/kubectl/kubectl.ts`: the
//! version chosen from the same `versions.json`, prepared once per version
//! under the lock the Electron build takes, downloaded only when pinned, and
//! put in place only when its SHA-256 equals its pin.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::foundation::download::{self, Trust};
use crate::foundation::lockfile::Lock;
use crate::messaging::Log;

const PLATFORM: &str = "darwin";
const ARCH: &str = "arm64";
const BINARY: &str = "kubectl";
/// `downloadStallTimeout` of `kubectl.ts`.
pub const STALL: Duration = Duration::from_secs(30);
/// The URL of the `default` mirror of `packageMirrors`.
pub const DEFAULT_MIRROR: &str = "https://dl.k8s.io/release";

/// The version map, the pins and the bundled kubectl's version.
pub struct Versions {
    map: HashMap<String, String>,
    checksums: Value,
    bundled: String,
}

impl Versions {
    /// The files of `packages/kubectl-versions/build/` and the `config` of
    /// `freelens/package.json`, as the Electron build bundles them.
    pub fn embedded() -> Self {
        Self::from_files(
            include_str!("../../../../packages/kubectl-versions/build/versions.json"),
            include_str!("../../../../packages/kubectl-versions/build/checksums.json"),
            include_str!("../../../../freelens/package.json"),
        )
    }

    pub fn from_files(versions: &str, checksums: &str, package: &str) -> Self {
        let pairs: Vec<(String, String)> =
            serde_json::from_str(versions).expect("versions.json is a list of pairs");
        let package: Value = serde_json::from_str(package).expect("package.json is JSON");
        let bundled = package["config"]["bundledKubectlVersion"]
            .as_str()
            .expect("config.bundledKubectlVersion")
            .to_string();
        Self::new(
            pairs,
            serde_json::from_str(checksums).expect("checksums.json is JSON"),
            &bundled,
        )
    }

    /// The map with the bundled version's minor added last, so that it wins
    /// (`version-map.injectable.ts`).
    pub fn new(pairs: Vec<(String, String)>, checksums: Value, bundled: &str) -> Self {
        let mut map: HashMap<String, String> = pairs.into_iter().collect();
        if let Some((major, minor, _)) = parse_semver(bundled) {
            map.insert(format!("{major}.{minor}"), bundled.to_string());
        }
        Self {
            map,
            checksums,
            bundled: bundled.to_string(),
        }
    }

    pub fn bundled(&self) -> &str {
        &self.bundled
    }

    /// The kubectl version for a cluster version, and whether the map gave
    /// it: by `major.minor` when mapped, else `major.minor.patch`, the
    /// bundled version standing in for one that does not parse.
    pub fn for_cluster(&self, cluster_version: Option<&str>) -> (String, bool) {
        let (major, minor, patch) = cluster_version
            .and_then(parse_semver)
            .or_else(|| parse_semver(&self.bundled))
            .unwrap_or_default();
        match self.map.get(&format!("{major}.{minor}")) {
            Some(version) => (version.clone(), true),
            None => (format!("{major}.{minor}.{patch}"), false),
        }
    }

    /// The pin of a version for macOS on Apple Silicon.
    pub fn pin(&self, version: &str) -> Option<String> {
        self.checksums[version][format!("{PLATFORM}/{ARCH}")]["sha256"]
            .as_str()
            .map(str::to_string)
    }
}

/// `major.minor.patch` of a semantic version, a leading `v` allowed and a
/// pre-release or build part dropped; `None` for anything else.
pub fn parse_semver(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let core = text.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut number = || {
        let part = parts.next()?;
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    let version = (number()?, number()?, number()?);
    parts.next().is_none().then_some(version)
}

/// The settings `kubectl.ts` reads.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub download: bool,
    pub kubectl_path: Option<String>,
    pub download_dir: Option<String>,
    /// `downloadMirror`: `custom`, or anything else for the default.
    pub mirror: String,
    pub custom_mirror: String,
    pub https_proxy: Option<String>,
    pub allow_untrusted: bool,
}

impl Settings {
    /// The mirror's URL (`getDownloadMirror`).
    pub fn mirror_url(&self) -> String {
        if self.mirror == "custom" {
            let custom = self.custom_mirror.trim().trim_end_matches('/');
            if !custom.is_empty() {
                return custom.to_string();
            }
        }
        DEFAULT_MIRROR.to_string()
    }
}

/// A report of a phase or a problem.
pub type OnText = Arc<dyn Fn(&str) + Send + Sync>;
/// A report of the bytes downloaded so far and the total, when known.
pub type OnDownload = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

/// What a caller is told while kubectl is prepared, all optional.
#[derive(Clone, Default)]
pub struct Progress {
    pub on_phase: Option<OnText>,
    pub on_download: Option<OnDownload>,
    pub on_problem: Option<OnText>,
}

impl Progress {
    fn problem(&self, message: &str) {
        if let Some(on_problem) = &self.on_problem {
            on_problem(message);
        }
    }
}

/// What to do when the bundled kubectl does not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenBundleUnusable {
    /// The bare binary name, the lookup left to `PATH`.
    UsePath,
    /// A refusal, for a caller that must have a kubectl of the application.
    Refuse,
}

#[derive(Default)]
struct ListenerState {
    phase: Option<String>,
    problems: Vec<String>,
    next: usize,
    listeners: Vec<(usize, Progress)>,
}

/// The listeners of one preparation: a caller that joins gets the phase and
/// the problems so far (`ProgressListeners`).
#[derive(Default)]
struct Listeners {
    state: Mutex<ListenerState>,
}

impl Listeners {
    fn add(&self, progress: &Progress) -> usize {
        let (id, phase, problems) = {
            let mut state = self.state.lock().expect("the listeners lock");
            state.next += 1;
            let id = state.next;
            state.listeners.push((id, progress.clone()));
            (id, state.phase.clone(), state.problems.clone())
        };
        if let (Some(phase), Some(on_phase)) = (phase, &progress.on_phase) {
            on_phase(&phase);
        }
        for problem in problems {
            progress.problem(&problem);
        }
        id
    }

    fn remove(&self, id: usize) {
        self.state
            .lock()
            .expect("the listeners lock")
            .listeners
            .retain(|(listener, _)| *listener != id);
    }

    fn each(&self) -> Vec<Progress> {
        let state = self.state.lock().expect("the listeners lock");
        state
            .listeners
            .iter()
            .map(|(_, progress)| progress.clone())
            .collect()
    }

    fn phase(&self, message: &str) {
        self.state.lock().expect("the listeners lock").phase = Some(message.to_string());
        for progress in self.each() {
            if let Some(on_phase) = &progress.on_phase {
                on_phase(message);
            }
        }
    }

    fn problem(&self, message: &str) {
        self.state
            .lock()
            .expect("the listeners lock")
            .problems
            .push(message.to_string());
        for progress in self.each() {
            progress.problem(message);
        }
    }

    fn download(&self, transferred: u64, total: Option<u64>) {
        for progress in self.each() {
            if let Some(on_download) = &progress.on_download {
                on_download(transferred, total);
            }
        }
    }
}

struct Preparation {
    listeners: Arc<Listeners>,
    result: Shared<BoxFuture<'static, bool>>,
}

/// What every `Kubectl` shares: the versions, the bundled kubectl, the
/// default download directory and the preparations in progress.
pub struct Preparer {
    versions: Arc<Versions>,
    bundled_path: PathBuf,
    default_dir: PathBuf,
    trust: Trust,
    log: Log,
    preparations: Mutex<HashMap<PathBuf, Preparation>>,
    invalid_bundle: AtomicBool,
}

impl Preparer {
    /// `default_dir` is `<data>/binaries/kubectl`.
    pub fn new(
        versions: Arc<Versions>,
        bundled_path: PathBuf,
        default_dir: PathBuf,
        trust: Trust,
        log: Log,
    ) -> Arc<Self> {
        Arc::new(Self {
            versions,
            bundled_path,
            default_dir,
            trust,
            log,
            preparations: Mutex::new(HashMap::new()),
            invalid_bundle: AtomicBool::new(false),
        })
    }

    pub fn bundled_path(&self) -> &Path {
        &self.bundled_path
    }
}

/// The kubectl of one cluster version (`Kubectl`).
pub struct Kubectl {
    job: Job,
}

/// What a preparation needs, owned, so that it can run on its own.
#[derive(Clone)]
struct Job {
    preparer: Arc<Preparer>,
    settings: Settings,
    version: String,
    url: String,
    dir: PathBuf,
    path: PathBuf,
}

impl Job {
    fn log(&self, line: &str) {
        (self.preparer.log)(line);
    }

    fn bundled(&self) -> &str {
        self.preparer.versions.bundled()
    }
}

impl Kubectl {
    pub fn new(preparer: Arc<Preparer>, settings: Settings, cluster_version: Option<&str>) -> Self {
        let (version, mapped) = preparer.versions.for_cluster(cluster_version);
        (preparer.log)(&format!(
            "debug: Set kubectl version {version} for cluster version {} using {}",
            cluster_version.unwrap_or_default(),
            if mapped { "version map" } else { "fallback" }
        ));
        let url = format!(
            "{}/v{version}/bin/{PLATFORM}/{ARCH}/{BINARY}",
            settings.mirror_url()
        );
        let download_dir = settings
            .download_dir
            .as_deref()
            .filter(|dir| !dir.is_empty())
            .map_or_else(
                || preparer.default_dir.clone(),
                |dir| Path::new(dir).join("kubectl"),
            );
        let dir = download_dir.join(&version);
        let path = dir.join(BINARY);
        Self {
            job: Job {
                preparer,
                settings,
                version,
                url,
                dir,
                path,
            },
        }
    }

    pub fn version(&self) -> &str {
        &self.job.version
    }

    pub fn url(&self) -> &str {
        &self.job.url
    }

    pub fn dir(&self) -> &Path {
        &self.job.dir
    }

    /// Where the kubectl of this version is put, whether or not it is there.
    pub fn version_matched_path(&self) -> &Path {
        &self.job.path
    }

    pub fn pin(&self) -> Option<String> {
        self.job.preparer.versions.pin(&self.job.version)
    }

    /// Downloads this version and puts it in place when its digest matches
    /// its pin (`downloadKubectl`), outside any preparation.
    pub async fn download(&self, progress: &Progress) -> Result<(), String> {
        let listeners = Listeners::default();
        let id = listeners.add(progress);
        let downloaded = download(&self.job, &listeners).await;
        listeners.remove(id);
        downloaded
    }

    /// The kubectl to run (`getPath`): the user's when downloading is off,
    /// else the version-matched one, prepared when missing, else the bundled
    /// one; the bare name when the bundle does not run, or a refusal.
    pub async fn path(
        &self,
        progress: &Progress,
        when: WhenBundleUnusable,
    ) -> Result<PathBuf, String> {
        let job = &self.job;
        if !job.settings.download {
            return Ok(job
                .settings
                .kubectl_path
                .as_deref()
                .filter(|path| !path.is_empty())
                .map_or_else(|| job.preparer.bundled_path.clone(), PathBuf::from));
        }
        // Checked on every call, so that a bundle that works again is used again.
        let usable = check_binary(job, &job.preparer.bundled_path, false).await;
        job.preparer.invalid_bundle.store(!usable, Ordering::SeqCst);
        if !usable {
            let problem = format!(
                "The bundled kubectl v{} is not usable, so kubectl v{} was not prepared",
                job.bundled(),
                job.version
            );
            return match when {
                WhenBundleUnusable::Refuse => Err(format!(
                    "{problem} and Freelens has no kubectl of its own to run"
                )),
                WhenBundleUnusable::UsePath => {
                    progress.problem(&format!("{problem} - using whichever kubectl is on PATH"));
                    Ok(PathBuf::from(BINARY))
                }
            };
        }
        if self.ensure(progress).await {
            Ok(job.path.clone())
        } else {
            job.log(&format!(
                "error: Failed to ensure kubectl {}, fallback to the bundled version",
                job.version
            ));
            Ok(job.preparer.bundled_path.clone())
        }
    }

    /// Makes this version ready (`ensureKubectl`): callers that ask at once
    /// share one preparation and its outcome.
    pub async fn ensure(&self, progress: &Progress) -> bool {
        let job = &self.job;
        if !job.settings.download {
            return true;
        }
        let (listeners, result) = {
            let mut preparations = job
                .preparer
                .preparations
                .lock()
                .expect("the preparations lock");
            let preparation = preparations.entry(job.dir.clone()).or_insert_with(|| {
                let listeners = Arc::new(Listeners::default());
                let owned = job.clone();
                let reporting = Arc::clone(&listeners);
                let result = async move {
                    let ready = prepare(&owned, &reporting).await;
                    owned
                        .preparer
                        .preparations
                        .lock()
                        .expect("the preparations lock")
                        .remove(&owned.dir);
                    ready
                }
                .boxed()
                .shared();
                Preparation { listeners, result }
            });
            (
                Arc::clone(&preparation.listeners),
                preparation.result.clone(),
            )
        };
        let id = listeners.add(progress);
        let ready = result.await;
        listeners.remove(id);
        ready
    }
}

/// The OS error codes that mean a binary is busy for a moment, not broken.
fn is_transient(error: &std::io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EBUSY | libc::ETXTBSY | libc::EAGAIN | libc::EPERM | libc::EACCES)
    )
}

/// Runs `kubectl version --client --output json` (`checkBinary`); a
/// downloaded file of this version that fails is deleted.
async fn check_binary(job: &Job, path: &Path, check_version: bool) -> bool {
    if !path.exists() {
        return false;
    }
    let discard = || {
        if path == job.path {
            let _ = fs::remove_file(path);
        }
    };
    let output = tokio::process::Command::new(path)
        .args(["version", "--client", "--output", "json"])
        .output()
        .await;
    let output = match output {
        Ok(output) if output.status.success() => output,
        Err(error) if is_transient(&error) => {
            job.log(&format!(
                "warn: Local kubectl could not be verified because of a transient error ({error}), keeping the binary"
            ));
            return true;
        }
        Ok(output) => {
            job.log(&format!(
                "error: Local kubectl failed to run properly ({}), unlinking",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
            discard();
            return false;
        }
        Err(error) => {
            job.log(&format!(
                "error: Local kubectl failed to run properly ({error}), unlinking"
            ));
            discard();
            return false;
        }
    };
    let parsed: Result<Value, _> = serde_json::from_slice(&output.stdout);
    let Ok(parsed) = parsed else {
        job.log(&format!(
            "error: Local kubectl failed to run properly ({}), unlinking",
            parsed
                .err()
                .map(|error| error.to_string())
                .unwrap_or_default()
        ));
        discard();
        return false;
    };
    if !check_version {
        return true;
    }
    let Some(version) = parsed["clientVersion"]["gitVersion"].as_str() else {
        job.log("error: Local kubectl failed to return correct shaped response, unlinking");
        discard();
        return false;
    };
    if version == job.version || version == format!("v{}", job.version) {
        job.log(&format!("debug: Local kubectl is version {}", job.version));
        true
    } else {
        job.log(&format!(
            "error: Local kubectl is version {version}, expected {}, unlinking",
            job.version
        ));
        discard();
        false
    }
}

/// The bundled kubectl put into its version directory when the versions are
/// the same (`checkBundled`).
fn check_bundled(job: &Job) -> bool {
    if job.version != job.bundled() {
        return false;
    }
    if job.path.exists() {
        return true;
    }
    // A hard link to the bundled kubectl, which macOS has checked already, so
    // that its first run here does not wait for a whole new check of 60 MB
    // (research R6); a copy where a link cannot be made, as across volumes.
    let copied = fs::hard_link(&job.preparer.bundled_path, &job.path).or_else(|_| {
        fs::copy(&job.preparer.bundled_path, &job.path)
            .and_then(|_| fs::set_permissions(&job.path, fs::Permissions::from_mode(0o755)))
    });
    match copied {
        Ok(()) => true,
        Err(error) => {
            job.log(&format!(
                "error: Could not copy the bundled kubectl to app-data: {error}"
            ));
            false
        }
    }
}

fn using_bundled(job: &Job) -> String {
    format!("using the bundled v{}", job.bundled())
}

/// `prepareKubectl`.
async fn prepare(job: &Job, listeners: &Listeners) -> bool {
    let version = &job.version;
    if job.preparer.invalid_bundle.load(Ordering::SeqCst) {
        job.log("error: Detected invalid bundle binary, returning ...");
        listeners.problem(&format!(
            "The bundled kubectl v{} was found not usable, so kubectl v{version} was not prepared",
            job.bundled()
        ));
        return false;
    }
    if let Err(error) = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(&job.dir)
    {
        listeners.problem(&format!(
            "Failed to prepare kubectl v{version} ({error}) - {}",
            using_bundled(job)
        ));
        return false;
    }
    if job.preparer.versions.pin(version).is_none() {
        job.log(&format!(
            "error: No verified checksum is pinned for kubectl {version} on {PLATFORM}/{ARCH}, so it will not be downloaded. The bundled kubectl {} is used instead; set the \"Path to kubectl binary\" preference (kubectlBinariesPath) to use a different one.",
            job.bundled()
        ));
        listeners.problem(&format!(
            "No verified checksum is pinned for kubectl v{version} on {PLATFORM}/{ARCH}, so it was not downloaded - {}",
            using_bundled(job)
        ));
        return false;
    }
    let locked = match fs::canonicalize(&job.dir) {
        Ok(real) => {
            Lock::acquire_waiting(&real, || {
                job.log(&format!(
                    "[KUBECTL]: waiting for another process to prepare kubectl {version}"
                ));
                listeners.phase(&format!(
                    "Waiting for another Freelens process to prepare kubectl v{version} ..."
                ));
            })
            .await
        }
        Err(error) => Err(error.to_string()),
    };
    let lock = match locked {
        Ok(lock) => lock,
        Err(error) => {
            job.log(&format!(
                "error: [KUBECTL]: Failed to get a lock for {version} {error}"
            ));
            listeners.problem(&format!(
                "Failed to get a lock for kubectl v{version} ({error}) - {}",
                using_bundled(job)
            ));
            return false;
        }
    };
    job.log(&format!("debug: Acquired a lock for {version}"));
    let ready = prepare_locked(job, listeners).await;
    job.log(&format!("debug: [KUBECTL]: Releasing lock for {version}"));
    drop(lock);
    ready
}

/// `prepareLockedKubectl`.
async fn prepare_locked(job: &Job, listeners: &Listeners) -> bool {
    let version = &job.version;
    let bundled = check_bundled(job);
    let mut valid = check_binary(job, &job.path, !bundled).await;
    if !valid && !bundled {
        if let Err(error) = download(job, listeners).await {
            job.log(&format!(
                "error: [KUBECTL]: failed to download kubectl {error}"
            ));
            listeners.problem(&format!(
                "Failed to download kubectl v{version} ({error}) - {}",
                using_bundled(job)
            ));
            return false;
        }
        listeners.phase(&format!("Verifying kubectl v{version} ..."));
        valid = check_binary(job, &job.path, false).await;
        if !valid {
            listeners.problem(&format!(
                "The downloaded kubectl v{version} did not run properly - {}",
                using_bundled(job)
            ));
            return false;
        }
    }
    if !valid {
        listeners.problem(&format!(
            "The local kubectl v{version} did not run properly - {}",
            using_bundled(job)
        ));
        return false;
    }
    true
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).expect("the system's random source");
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `downloadKubectl`: never without a pin, and in place only when the
/// digest of what arrived equals it.
async fn download(job: &Job, listeners: &Listeners) -> Result<(), String> {
    let version = &job.version;
    let pin = job.preparer.versions.pin(version).ok_or_else(|| {
        format!("No verified checksum is pinned for kubectl {version} on {PLATFORM}/{ARCH}")
    })?;
    fs::create_dir_all(&job.dir).map_err(|error| error.to_string())?;
    job.log(&format!(
        "Downloading kubectl {version} from {} to {}",
        job.url,
        job.path.display()
    ));
    listeners.phase(&format!("Downloading kubectl v{version} ..."));
    let progress = |transferred: u64, total: Option<u64>| listeners.download(transferred, total);
    let bytes = download::download_binary(
        &job.url,
        job.settings.https_proxy.as_deref(),
        job.settings.allow_untrusted,
        &job.preparer.trust,
        STALL,
        &progress,
    )
    .await
    .map_err(|error| format!("Failed to download kubectl binary: {error}"))?;
    if bytes.is_empty() {
        return Err("Empty content of kubectl binary".into());
    }
    let temporary = PathBuf::from(format!("{}.download-{}", job.path.display(), random_hex(8)));
    let placed = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(|error| error.to_string())?;
        file.write_all(&bytes).map_err(|error| error.to_string())?;
        drop(file);
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if digest != pin {
            return Err(format!(
                "Checksum mismatch for kubectl {version} downloaded from {}: expected sha256 {pin}, got {digest}",
                job.url
            ));
        }
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755))
            .and_then(|()| fs::rename(&temporary, &job.path))
            .map_err(|error| error.to_string())
    })();
    if placed.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    placed?;
    job.log("debug: kubectl binary download finished");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn versions() -> Versions {
        Versions::new(
            vec![
                ("1.35".into(), "1.35.10".into()),
                ("1.36".into(), "1.36.6".into()),
                ("1.37".into(), "1.37.1".into()),
            ],
            json!({
                "1.36.6": {"darwin/arm64": {"url": "u", "sha256": "pin-1.36.6"},
                           "linux/x64": {"url": "u", "sha256": "linux-pin"}},
                "1.37.2": {"darwin/arm64": {"url": "u", "sha256": "pin-1.37.2"}},
                "1.38.0": {"linux/arm64": {"url": "u", "sha256": "linux-only"}},
            }),
            "1.37.2",
        )
    }

    fn kubectl(settings: Settings, cluster_version: Option<&str>) -> Kubectl {
        let preparer = Preparer::new(
            Arc::new(versions()),
            PathBuf::from("/bundle/arm64/kubectl"),
            PathBuf::from("/data/binaries/kubectl"),
            Trust::Platform,
            Arc::new(|_: &str| {}),
        );
        Kubectl::new(preparer, settings, cluster_version)
    }

    fn downloading() -> Settings {
        Settings {
            download: true,
            ..Settings::default()
        }
    }

    #[test]
    fn semantic_versions_are_read_with_or_without_v_and_a_pre_release() {
        assert_eq!(parse_semver("v1.37.0"), Some((1, 37, 0)));
        assert_eq!(parse_semver("1.30.2-eks-1234"), Some((1, 30, 2)));
        assert_eq!(parse_semver("v1.29.4-gke.1043002"), Some((1, 29, 4)));
        assert_eq!(parse_semver("v1.31.1+k3s1"), Some((1, 31, 1)));
        assert_eq!(parse_semver("1.30"), None);
        assert_eq!(parse_semver("1.30.x"), None);
        assert_eq!(parse_semver("1.2.3.4"), None);
        assert_eq!(parse_semver(""), None);
    }

    // contracts/kubectl.md, "The version"

    #[test]
    fn a_mapped_minor_gives_the_mapped_version() {
        assert_eq!(kubectl(downloading(), Some("v1.36.0")).version(), "1.36.6");
    }

    #[test]
    fn the_bundled_minor_gives_the_bundled_version_over_the_map() {
        assert_eq!(kubectl(downloading(), Some("v1.37.0")).version(), "1.37.2");
    }

    #[test]
    fn an_unmapped_minor_gives_the_cluster_s_own_version_without_its_pre_release() {
        assert_eq!(
            kubectl(downloading(), Some("v1.38.4-rc.1")).version(),
            "1.38.4"
        );
    }

    #[test]
    fn no_version_or_one_that_does_not_parse_is_taken_as_the_bundled_one() {
        assert_eq!(kubectl(downloading(), None).version(), "1.37.2");
        assert_eq!(kubectl(downloading(), Some("weird")).version(), "1.37.2");
    }

    #[test]
    fn the_pin_is_that_of_darwin_arm64_or_none() {
        assert_eq!(
            kubectl(downloading(), Some("v1.36.1")).pin(),
            Some("pin-1.36.6".into())
        );
        assert_eq!(kubectl(downloading(), Some("v1.35.1")).pin(), None);
        assert_eq!(kubectl(downloading(), Some("v1.38.0")).pin(), None);
    }

    #[test]
    fn the_url_follows_the_mirror_setting() {
        assert_eq!(
            kubectl(downloading(), Some("v1.36.0")).url(),
            "https://dl.k8s.io/release/v1.36.6/bin/darwin/arm64/kubectl"
        );
        let custom = |mirror: &str| Settings {
            mirror: "custom".into(),
            custom_mirror: mirror.into(),
            ..downloading()
        };
        assert_eq!(
            kubectl(custom(" https://mirror.example/k8s// "), Some("v1.36.0")).url(),
            "https://mirror.example/k8s/v1.36.6/bin/darwin/arm64/kubectl"
        );
        assert_eq!(
            kubectl(custom(""), Some("v1.36.0")).url(),
            "https://dl.k8s.io/release/v1.36.6/bin/darwin/arm64/kubectl"
        );
    }

    #[test]
    fn the_version_directory_follows_the_download_directory_setting() {
        let default = kubectl(downloading(), Some("v1.36.0"));
        assert_eq!(default.dir(), Path::new("/data/binaries/kubectl/1.36.6"));
        assert_eq!(
            default.version_matched_path(),
            Path::new("/data/binaries/kubectl/1.36.6/kubectl")
        );
        let chosen = kubectl(
            Settings {
                download_dir: Some("/somewhere".into()),
                ..downloading()
            },
            Some("v1.36.0"),
        );
        assert_eq!(
            chosen.version_matched_path(),
            Path::new("/somewhere/kubectl/1.36.6/kubectl")
        );
    }

    #[test]
    fn the_embedded_files_are_those_of_the_repository() {
        let versions = Versions::embedded();
        let package: Value =
            serde_json::from_str(include_str!("../../../../freelens/package.json")).unwrap();
        assert_eq!(
            versions.bundled(),
            package["config"]["bundledKubectlVersion"].as_str().unwrap()
        );
        let bundled = versions.bundled().to_string();
        let (major, minor, _) = parse_semver(&bundled).unwrap();
        assert_eq!(
            versions.for_cluster(Some(&format!("v{major}.{minor}.0"))),
            (bundled.clone(), true)
        );
        assert!(versions.pin(&bundled).is_some());
        let lock: Value =
            serde_json::from_str(include_str!("../../../../freelens/binaries.lock.json")).unwrap();
        assert_eq!(lock["kubectl"]["version"], bundled.as_str());
        assert_eq!(
            lock["kubectl"]["artifacts"]["darwin/arm64"]["sha256"].as_str(),
            versions.pin(&bundled).as_deref(),
            "the pin of the bundled kubectl is the digest binaries.lock.json holds"
        );
    }
}
