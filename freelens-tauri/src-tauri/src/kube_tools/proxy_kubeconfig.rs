/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The proxy kubeconfig of a cluster (`specs/010-main-kube-tools`, research
//! R4, contracts/access.md): the file tools run with, in the Electron build's
//! place and format (`main/kubeconfig-manager/kubeconfig-manager.ts`), naming
//! the core's listener as the server and holding no credential.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine;
use serde_json::{Value, json};

use crate::messaging::Log;

/// The command that hands the secret to kubectl as an `ExecCredential`
/// (research R3): the token comes from the tool's environment, never from
/// the file.
pub const CREDENTIAL_SCRIPT: &str = r#"printf '{"apiVersion":"client.authentication.k8s.io/v1","kind":"ExecCredential","status":{"token":"%s"}}' "$FREELENS_PROXY_TOKEN""#;

/// The files of one cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyKubeconfig {
    pub kubeconfig: PathBuf,
    pub cache: PathBuf,
}

/// What the file names.
pub struct Content<'a> {
    pub context: &'a str,
    pub cluster_id: &'a str,
    pub port: u16,
    pub certificate_pem: &'a str,
    pub namespace: Option<&'a str>,
}

/// The file, in the keys and order `dumpConfigYaml` writes.
pub fn render(content: &Content) -> Result<String, String> {
    let mut context = json!({"cluster": content.context, "user": "proxy"});
    if let Some(namespace) = content.namespace.filter(|namespace| !namespace.is_empty()) {
        context["namespace"] = json!(namespace);
    }
    let config = json!({
        "apiVersion": "v1",
        "kind": "Config",
        "preferences": {},
        "current-context": content.context,
        "clusters": [{
            "name": content.context,
            "cluster": {
                "certificate-authority-data": base64(content.certificate_pem.as_bytes()),
                "server": format!("https://127.0.0.1:{}/{}", content.port, content.cluster_id),
                "insecure-skip-tls-verify": false,
            },
        }],
        "contexts": [{"name": content.context, "context": context}],
        "users": [{
            "name": "proxy",
            "user": {
                "exec": {
                    "apiVersion": "client.authentication.k8s.io/v1",
                    "command": "/bin/sh",
                    "args": ["-c", CREDENTIAL_SCRIPT],
                    "interactiveMode": "Never",
                },
            },
        }],
    });
    serde_saphyr::to_string(&config).map_err(|error| error.to_string())
}

fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The proxy kubeconfigs of the run, by cluster id.
pub struct ProxyKubeconfigs {
    dir: PathBuf,
    /// The content written in this run, by cluster id.
    written: Mutex<HashMap<String, String>>,
    log: Log,
}

impl ProxyKubeconfigs {
    /// The files live in `<data>/proxy-kubeconfigs`.
    pub fn new(data_dir: &Path, log: Log) -> Self {
        Self {
            dir: data_dir.join("proxy-kubeconfigs"),
            written: Mutex::new(HashMap::new()),
            log,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn paths(&self, id: &str) -> ProxyKubeconfig {
        ProxyKubeconfig {
            kubeconfig: self.dir.join(format!("kubeconfig-{id}")),
            cache: self.dir.join(format!("kubecache-{id}")),
        }
    }

    /// The ids written in this run.
    pub fn written(&self) -> Vec<String> {
        self.written
            .lock()
            .expect("the proxy kubeconfigs lock")
            .keys()
            .cloned()
            .collect()
    }

    /// The files of `id`, written when this run has not written them or
    /// they are gone (`ensurePaths`); `content` is asked for only then.
    pub fn ensure(
        &self,
        id: &str,
        context: &str,
        content: impl FnOnce() -> Result<String, String>,
    ) -> Result<ProxyKubeconfig, String> {
        let paths = self.paths(id);
        let mut written = self.written.lock().expect("the proxy kubeconfigs lock");
        if written.contains_key(id) && paths.kubeconfig.exists() {
            return Ok(paths);
        }
        let text = content()
            .and_then(|text| self.write(&paths, &text).map(|()| text))
            .map_err(|error| {
                format!("Failed to create temp kubeconfig for freelens-proxy: {error}")
            })?;
        written.insert(id.to_string(), text);
        // The path only: the file goes into the log users attach to reports.
        (self.log)(&format!(
            "debug: [KUBECONFIG-MANAGER]: Created temp kubeconfig \"{context}\" at \"{}\"",
            paths.kubeconfig.display()
        ));
        Ok(paths)
    }

    /// Writes `content` again for an id written in this run when it differs,
    /// as the Electron build recreates the file when the default namespace
    /// changes; returns whether it wrote.
    pub fn update(&self, id: &str, content: &str) -> bool {
        let mut written = self.written.lock().expect("the proxy kubeconfigs lock");
        match written.get(id) {
            Some(current) if current != content => {
                let paths = self.paths(id);
                (self.log)("[CLUSTER]: Recreating proxy kubeconfig");
                match self.write(&paths, content) {
                    Ok(()) => {
                        written.insert(id.to_string(), content.to_string());
                        true
                    }
                    Err(error) => {
                        (self.log)(&format!(
                            "error: [CLUSTER]: failed to recreate proxy kubeconfig {error}"
                        ));
                        false
                    }
                }
            }
            _ => false,
        }
    }

    fn write(&self, paths: &ProxyKubeconfig, text: &str) -> Result<(), String> {
        let error = |error: std::io::Error| error.to_string();
        // Private, so that other users cannot reach the files in it.
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(error)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&paths.kubeconfig)
            .map_err(error)?;
        fs::set_permissions(&paths.kubeconfig, fs::Permissions::from_mode(0o600)).map_err(error)?;
        file.write_all(text.as_bytes()).map_err(error)?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&paths.cache)
            .map_err(error)
    }

    /// Removes the file and the cache directory of `id`, best effort and
    /// never failing (`clear`): a warning for each that cannot be removed.
    pub fn clear(&self, id: &str) {
        self.written
            .lock()
            .expect("the proxy kubeconfigs lock")
            .remove(id);
        let paths = self.paths(id);
        if !paths.kubeconfig.exists() && !paths.cache.exists() {
            return;
        }
        (self.log)(&format!(
            "[KUBECONFIG-MANAGER]: Deleting temporary kubeconfig: {} and its cache: {}",
            paths.kubeconfig.display(),
            paths.cache.display()
        ));
        for (path, removed) in [
            (&paths.kubeconfig, remove_file(&paths.kubeconfig)),
            (&paths.cache, remove_dir(&paths.cache)),
        ] {
            if let Err(error) = removed {
                (self.log)(&format!(
                    "warn: [KUBECONFIG-MANAGER]: Could not delete {}, leaving it in place: {error}",
                    path.display()
                ));
            }
        }
    }

    /// The ids that have a file in the directory, whatever run wrote it.
    pub fn on_disk(&self) -> Vec<String> {
        fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                entry
                    .file_name()
                    .to_str()?
                    .strip_prefix("kubeconfig-")
                    .map(str::to_string)
            })
            .collect()
    }
}

fn remove_file(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn remove_dir(path: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// The namespace of a context, as the file says, for when the cluster's
/// setting names none.
pub fn context_namespace(document: &Value, context: &str) -> Option<String> {
    document["contexts"]
        .as_array()?
        .iter()
        .find(|entry| entry["name"] == context)?["context"]["namespace"]
        .as_str()
        .filter(|namespace| !namespace.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "freelens-proxy-kubeconfig-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn logged() -> (Log, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&lines);
        (
            Arc::new(move |line: &str| kept.lock().unwrap().push(line.to_string())),
            lines,
        )
    }

    fn content(namespace: Option<&'static str>) -> Content<'static> {
        Content {
            context: "some-context",
            cluster_id: "some-cluster-id",
            port: 54321,
            certificate_pem: "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
            namespace,
        }
    }

    fn parsed(text: &str) -> Value {
        crate::catalog::kubeconfig::parse_yaml(text)
            .unwrap()
            .unwrap()
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_content_names_the_listener_the_certificate_and_the_credential_command() {
        let document = parsed(&render(&content(Some("some-namespace"))).unwrap());
        assert_eq!(document["current-context"], "some-context");
        let cluster = &document["clusters"][0];
        assert_eq!(cluster["name"], "some-context");
        assert_eq!(
            cluster["cluster"]["server"],
            "https://127.0.0.1:54321/some-cluster-id"
        );
        assert_eq!(cluster["cluster"]["insecure-skip-tls-verify"], false);
        assert_eq!(
            cluster["cluster"]["certificate-authority-data"],
            base64(content(None).certificate_pem.as_bytes())
        );
        let context = &document["contexts"][0];
        assert_eq!(context["name"], "some-context");
        assert_eq!(context["context"]["cluster"], "some-context");
        assert_eq!(context["context"]["user"], "proxy");
        assert_eq!(context["context"]["namespace"], "some-namespace");
        let user = &document["users"][0];
        assert_eq!(user["name"], "proxy");
        let exec = &user["user"]["exec"];
        assert_eq!(exec["apiVersion"], "client.authentication.k8s.io/v1");
        assert_eq!(exec["command"], "/bin/sh");
        assert_eq!(exec["args"], json!(["-c", CREDENTIAL_SCRIPT]));
        assert_eq!(exec["interactiveMode"], "Never");
    }

    #[test]
    fn without_a_namespace_the_context_has_none() {
        let document = parsed(&render(&content(None)).unwrap());
        assert!(
            document["contexts"][0]["context"]
                .get("namespace")
                .is_none()
        );
    }

    #[test]
    fn the_namespace_of_a_context_is_read_from_the_file() {
        let document = json!({"contexts": [
            {"name": "a", "context": {"namespace": "ns-a"}},
            {"name": "b", "context": {}},
        ]});
        assert_eq!(context_namespace(&document, "a"), Some("ns-a".into()));
        assert_eq!(context_namespace(&document, "b"), None);
        assert_eq!(context_namespace(&document, "c"), None);
    }

    // pc/main/__test__/kubeconfig-manager.test.ts

    #[test]
    fn the_file_and_the_cache_are_made_in_the_data_directory_with_private_modes() {
        let data = temp_dir();
        let (log, lines) = logged();
        let proxies = ProxyKubeconfigs::new(&data, log);
        let paths = proxies
            .ensure("some-cluster-id", "some-context", || {
                Ok("secret-free-content".into())
            })
            .unwrap();
        assert_eq!(
            paths,
            ProxyKubeconfig {
                kubeconfig: data.join("proxy-kubeconfigs/kubeconfig-some-cluster-id"),
                cache: data.join("proxy-kubeconfigs/kubecache-some-cluster-id"),
            }
        );
        assert_eq!(
            fs::read_to_string(&paths.kubeconfig).unwrap(),
            "secret-free-content"
        );
        assert_eq!(mode(&data.join("proxy-kubeconfigs")), 0o700);
        assert_eq!(mode(&paths.kubeconfig), 0o600);
        assert_eq!(mode(&paths.cache), 0o700);
        let lines = lines.lock().unwrap();
        assert!(
            lines
                .iter()
                .any(|line| line.contains(&paths.kubeconfig.display().to_string()))
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("secret-free-content"))
        );
    }

    #[test]
    fn a_file_of_an_earlier_run_is_written_again_on_the_first_ensure() {
        let data = temp_dir();
        let proxies = ProxyKubeconfigs::new(&data, Arc::new(|_: &str| {}));
        let paths = proxies.paths("id");
        fs::create_dir_all(paths.kubeconfig.parent().unwrap()).unwrap();
        fs::write(&paths.kubeconfig, "old port and certificate").unwrap();
        proxies.ensure("id", "ctx", || Ok("new".into())).unwrap();
        assert_eq!(fs::read_to_string(&paths.kubeconfig).unwrap(), "new");
    }

    #[test]
    fn the_file_is_written_once_while_it_is_there_and_again_once_it_is_gone() {
        let data = temp_dir();
        let proxies = ProxyKubeconfigs::new(&data, Arc::new(|_: &str| {}));
        let asked = AtomicUsize::new(0);
        let ask = || {
            asked.fetch_add(1, Ordering::SeqCst);
            Ok("text".to_string())
        };
        let paths = proxies.ensure("id", "ctx", ask).unwrap();
        proxies.ensure("id", "ctx", ask).unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        fs::remove_file(&paths.kubeconfig).unwrap();
        proxies.ensure("id", "ctx", ask).unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert!(paths.kubeconfig.exists());
    }

    #[test]
    fn a_failure_to_write_says_what_it_was_for() {
        let data = temp_dir();
        fs::write(data.join("proxy-kubeconfigs"), "a file in the way").unwrap();
        let proxies = ProxyKubeconfigs::new(&data, Arc::new(|_: &str| {}));
        let error = proxies.ensure("id", "ctx", || Ok("x".into())).unwrap_err();
        assert!(error.starts_with("Failed to create temp kubeconfig for freelens-proxy: "));
    }

    #[test]
    fn clear_without_files_does_nothing_and_says_nothing() {
        let data = temp_dir();
        let (log, lines) = logged();
        let proxies = ProxyKubeconfigs::new(&data, log);
        proxies.clear("id");
        proxies.clear("id");
        assert!(lines.lock().unwrap().is_empty());
    }

    #[test]
    fn clear_removes_both_and_can_be_called_again() {
        let data = temp_dir();
        let (log, lines) = logged();
        let proxies = ProxyKubeconfigs::new(&data, log);
        let paths = proxies.ensure("id", "ctx", || Ok("x".into())).unwrap();
        fs::write(paths.cache.join("cached"), "x").unwrap();
        proxies.clear("id");
        assert!(!paths.kubeconfig.exists());
        assert!(!paths.cache.exists());
        assert!(
            !lines
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.starts_with("warn: "))
        );
        let before = lines.lock().unwrap().len();
        proxies.clear("id");
        assert_eq!(lines.lock().unwrap().len(), before);
        // Written again on the next ensure.
        proxies.ensure("id", "ctx", || Ok("x".into())).unwrap();
        assert!(paths.kubeconfig.exists());
    }

    #[test]
    fn clear_warns_once_for_each_removal_that_fails_and_tries_both() {
        let data = temp_dir();
        let (log, lines) = logged();
        let proxies = ProxyKubeconfigs::new(&data, log);
        let paths = proxies.ensure("id", "ctx", || Ok("x".into())).unwrap();
        let dir = data.join("proxy-kubeconfigs");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        proxies.clear("id");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let warnings = lines
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with("warn: "))
            .count();
        assert_eq!(warnings, 2);
        assert!(paths.kubeconfig.exists());
    }

    #[test]
    fn update_rewrites_only_a_file_of_this_run_whose_content_changed() {
        let data = temp_dir();
        let proxies = ProxyKubeconfigs::new(&data, Arc::new(|_: &str| {}));
        assert!(!proxies.update("id", "x"));
        let paths = proxies.ensure("id", "ctx", || Ok("x".into())).unwrap();
        assert!(!proxies.update("id", "x"));
        assert!(proxies.update("id", "y"));
        assert_eq!(fs::read_to_string(paths.kubeconfig).unwrap(), "y");
    }

    #[test]
    fn the_ids_on_disk_are_those_of_the_files() {
        let data = temp_dir();
        let proxies = ProxyKubeconfigs::new(&data, Arc::new(|_: &str| {}));
        proxies.ensure("a", "ctx", || Ok("x".into())).unwrap();
        proxies.ensure("b", "ctx", || Ok("x".into())).unwrap();
        let mut ids = proxies.on_disk();
        ids.sort();
        assert_eq!(ids, ["a", "b"]);
    }
}
