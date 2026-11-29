/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The shell sync of `specs/009-main-cluster-connection/contracts/shell-sync.md`,
//! the lookup of `specs/011-main-shell-env/contracts/terminal-shell-lookup.md`
//! and the environment of a login shell of
//! `specs/011-main-shell-env/contracts/login-environment.md`, with real shells
//! written as scripts in a temporary directory.

mod fake_api;

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fake_api::temp_dir;
use freelens_tauri::catalog::{Catalog, CatalogLog};
use freelens_tauri::cluster::Clusters;
use freelens_tauri::foundation::paths::BuildKind;
use freelens_tauri::foundation::shell_env::{Env, ShellEnv, shell_of, terminal_shell};
use freelens_tauri::foundation::terminal_shell::find_file;
use freelens_tauri::messaging::{Channels, Log, Messaging, routes};
use freelens_tauri::stores::{Machine, StoreName, Stores};
use freelens_tauri::{Checks, register_core};
use http::{Method, Request, header};
use serde_json::{Value, json};

const MAIN: &str = "freelens-app://renderer.freelens.app";

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn core_env() -> Env {
    HashMap::from([
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ("HOME".to_string(), "/core-home".to_string()),
    ])
}

struct Logged(Arc<Mutex<Vec<String>>>);

fn log() -> (Log, Logged) {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = Arc::clone(&lines);
    (
        Arc::new(move |line| sink.lock().unwrap().push(line.to_string())),
        Logged(lines),
    )
}

async fn poll(messaging: &Messaging, session: &str) -> Vec<Value> {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("{MAIN}/ipc/poll"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(
            json!({"session": session, "after": 0})
                .to_string()
                .into_bytes(),
        )
        .unwrap();
    let response = tokio::time::timeout(
        Duration::from_millis(300),
        routes::handle(request, &Catalog::empty(), messaging),
    )
    .await;
    match response {
        Ok(response) => {
            let body: Value = serde_json::from_slice(response.body()).unwrap();
            body["messages"].as_array().unwrap().clone()
        }
        // The poll waits: nothing came.
        Err(_) => Vec::new(),
    }
}

#[tokio::test]
async fn the_login_shell_s_environment_is_merged_and_never_logged() {
    let dir = temp_dir("shell-ok");
    // A shell that adds a folder to PATH and a variable, as a profile does.
    let shell = script(
        &dir,
        "testshell",
        "export FROM_SHELL=placeholder-shell-secret\nexport PATH=/opt/test/bin:$PATH\neval \"$4\"\n",
    );
    let (log, logged) = log();
    let started = Instant::now();
    let shell_env = ShellEnv::start_with(
        shell.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(10),
        log,
    );
    // It does not hold the caller back (FR-033).
    assert!(started.elapsed() < Duration::from_millis(100));

    let vars = shell_env.vars().await;
    assert_eq!(vars["FROM_SHELL"], "placeholder-shell-secret");
    assert!(vars["PATH"].starts_with("/opt/test/bin:"));
    assert!(vars["PATH"].ends_with("/usr/bin:/bin"));
    assert_eq!(vars["HOME"], "/core-home");
    assert_eq!(vars["LANG"], "en_US.UTF-8");
    assert!(!vars.contains_key("ITERM_SHELL_INTEGRATION_INSTALLED"));
    assert_eq!(shell_env.take_failure(), None);
    let lines = logged.0.lock().unwrap().clone();
    assert_eq!(
        lines,
        [
            "🐚 Syncing shell environment",
            "[SHELL-SYNC]: Synced shell env"
        ]
    );
    assert!(
        lines
            .iter()
            .all(|line| !line.contains("placeholder-shell-secret"))
    );
}

#[tokio::test]
async fn the_environment_is_there_for_a_caller_that_comes_after_the_sync() {
    let dir = temp_dir("shell-late-caller");
    let shell = script(&dir, "testshell", "eval \"$4\"\n");
    let (log, logged) = log();
    let shell_env = ShellEnv::start_with(
        shell.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(10),
        log,
    );
    // Nobody waits while the sync runs, as when the first terminal opens
    // after it (specs/005-terminal-pty).
    let started = Instant::now();
    while logged.0.lock().unwrap().len() < 2 {
        assert!(started.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    let vars = tokio::time::timeout(Duration::from_secs(2), shell_env.vars())
        .await
        .expect("the synced environment, kept for later callers");
    assert_eq!(vars["HOME"], "/core-home");
}

// pc/features/shell-sync/startup-failure-notification.test.ts

#[tokio::test]
async fn a_failure_reaches_the_main_window_once_when_its_page_loads() {
    let dir = temp_dir("shell-fails");
    let shell = script(
        &dir,
        "testshell",
        "echo some-shell-sync-error >&2\nexit 1\n",
    );
    let (log, logged) = log();
    let channels = Channels::with_log(Arc::clone(&log));
    let sender = channels.sender();
    let messaging = channels.build();
    let shell_env = ShellEnv::start_with(
        shell.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(10),
        log,
    );
    shell_env.deliver_failures(&sender);
    // The core's own environment, when the shell fails.
    assert_eq!(*shell_env.vars().await, core_env());

    let first = poll(&messaging, "s1").await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["channel"], "shell-sync-failed-channel");
    let text = first[0]["payload"].as_str().unwrap();
    assert!(text.starts_with("Shell did not exit successfully: {"));
    assert!(text.contains("some-shell-sync-error"));
    assert!(
        logged
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.starts_with("[SHELL-SYNC]: Shell did not exit successfully"))
    );

    // A reload of the main window does not show it again.
    assert!(poll(&messaging, "s2").await.is_empty());
}

#[tokio::test]
async fn a_success_sends_nothing() {
    let dir = temp_dir("shell-quiet");
    let shell = script(&dir, "testshell", "eval \"$4\"\n");
    let (log, _) = log();
    let channels = Channels::with_log(Arc::clone(&log));
    let sender = channels.sender();
    let messaging = channels.build();
    let shell_env = ShellEnv::start_with(
        shell.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(10),
        log,
    );
    shell_env.deliver_failures(&sender);
    shell_env.vars().await;
    assert!(poll(&messaging, "s1").await.is_empty());
}

#[tokio::test]
async fn a_shell_past_its_limit_is_killed_with_its_children() {
    let dir = temp_dir("shell-slow");
    let pid_file = dir.join("child.pid");
    let shell = script(
        &dir,
        "testshell",
        &format!("sleep 30 &\necho $! > '{}'\nwait\n", pid_file.display()),
    );
    let (log, _) = log();
    let shell_env = ShellEnv::start_with(
        shell.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_millis(500),
        log,
    );
    let vars = shell_env.vars().await;
    assert_eq!(*vars, core_env());
    let failure = shell_env.take_failure().unwrap();
    assert!(failure.starts_with(
        "Resolving shell environment is taking very long. Please review your shell configuration: timeout: {"
    ));
    let child: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // SAFETY: signal 0 only asks whether the process exists.
    let alive = unsafe { libc::kill(child, 0) } == 0;
    assert!(!alive, "the shell's child was left running");
}

#[tokio::test]
async fn a_shell_that_cannot_start_fails_with_spawn() {
    let (log, _) = log();
    let shell_env = ShellEnv::start_with(
        "/no/such/shell".into(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(5),
        log,
    );
    shell_env.vars().await;
    assert!(
        shell_env
            .take_failure()
            .unwrap()
            .starts_with("Failed to spawn /no/such/shell: {")
    );
}

// The lookup of the terminal's shell (specs/011-main-shell-env,
// contracts/terminal-shell-lookup.md), on a core built as `run()` builds it.

struct LookupCore {
    dir: PathBuf,
    catalog: Catalog,
    messaging: Messaging,
    stores: Stores,
    clusters: Clusters,
    data_dir: PathBuf,
    lines: Arc<Mutex<Vec<String>>>,
}

impl LookupCore {
    fn frame(&self) -> String {
        format!(
            "freelens-app://{}.renderer.freelens.app",
            self.catalog.cluster_ids()[0]
        )
    }

    fn log(&self) -> Log {
        let sink = Arc::clone(&self.lines);
        Arc::new(move |line| sink.lock().unwrap().push(line.to_string()))
    }
}

/// A core whose catalog holds one cluster, which no test connects, with its
/// stores in a temporary data directory that syncs only that kubeconfig.
async fn lookup_core(name: &str) -> LookupCore {
    let dir = temp_dir(name);
    let kubeconfig = dir.join("kubeconfig");
    fs::write(
        &kubeconfig,
        json!({
            "apiVersion": "v1",
            "kind": "Config",
            "clusters": [{"name": "c", "cluster": {"server": "https://127.0.0.1:1"}}],
            "users": [{"name": "u", "user": {"token": "placeholder-token"}}],
            "contexts": [{"name": "lookup", "context": {"cluster": "c", "user": "u"}}],
            "current-context": "lookup",
        })
        .to_string(),
    )
    .unwrap();
    let data_dir = dir.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        data_dir.join("lens-user-store.json"),
        json!({"preferences": {"syncKubeconfigEntries": [{"filePath": kubeconfig}]}}).to_string(),
    )
    .unwrap();
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = Arc::clone(&lines);
    let log: Log = Arc::new(move |line| sink.lock().unwrap().push(line.to_string()));
    let stores = Stores::load(
        &data_dir,
        Machine {
            kube_dir: "/no/such/home/.kube".into(),
            timezone: "UTC".into(),
            build: BuildKind::Release,
        },
        Arc::clone(&log),
    );
    let catalog = Catalog::new_with_home(
        &stores,
        &data_dir,
        None,
        CatalogLog::new(Arc::clone(&log), false),
        Some("/no/such/home".into()),
    );
    let core = register_core(Checks::default(), "0.1.0".into(), &catalog, &stores, &log).unwrap();
    catalog.start();
    tokio::time::timeout(Duration::from_secs(10), catalog.scanned())
        .await
        .unwrap();
    assert_eq!(catalog.cluster_ids().len(), 1);
    LookupCore {
        dir,
        catalog,
        messaging: core.messaging,
        stores,
        clusters: core.clusters,
        data_dir,
        lines,
    }
}

/// The status and the body of a request on `look-up-terminal-shell`.
async fn look_up(core: &LookupCore, origin: &str, payload: Value) -> (u16, Value) {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("{origin}/ipc/request"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(
            json!({"channel": "look-up-terminal-shell", "payload": payload})
                .to_string()
                .into_bytes(),
        )
        .unwrap();
    let response = routes::handle(request, &core.catalog, &core.messaging).await;
    let body = serde_json::from_slice(response.body()).unwrap_or(Value::Null);
    (response.status().as_u16(), body)
}

async fn answer(core: &LookupCore, origin: &str, text: &str) -> Value {
    let (status, body) = look_up(core, origin, json!(text)).await;
    assert_eq!(status, 200, "{text}: {body}");
    body["payload"].clone()
}

/// A directory of shells: `fish` executable, `notes` not, `nu` a directory.
fn shells(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    fs::create_dir_all(bin.join("nu")).unwrap();
    script(&bin, "fish", "exit 0\n");
    let notes = script(&bin, "notes", "exit 0\n");
    fs::set_permissions(&notes, fs::Permissions::from_mode(0o644)).unwrap();
    bin
}

fn search_path(bin: &Path) -> ShellEnv {
    let mut env = core_env();
    env.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
    ShellEnv::ready(env)
}

#[tokio::test]
async fn a_shell_by_name_or_by_path_is_answered_from_the_main_window_and_a_frame() {
    let core = lookup_core("lookup-answers").await;
    let bin = shells(&core.dir);
    core.clusters.set_shell(search_path(&bin));
    let fish = bin.join("fish").to_string_lossy().into_owned();
    let frame = core.frame();
    for origin in [MAIN, frame.as_str()] {
        assert_eq!(
            answer(&core, origin, "fish").await,
            json!({"shell": "fish", "path": fish})
        );
        assert_eq!(
            answer(&core, origin, &fish).await,
            json!({"shell": fish, "path": fish})
        );
    }
    let notes = bin.join("notes").to_string_lossy().into_owned();
    let nu = bin.join("nu").to_string_lossy().into_owned();
    for text in ["elvish", "notes", "nu", notes.as_str(), nu.as_str()] {
        assert_eq!(answer(&core, MAIN, text).await, json!({"shell": text}));
    }
}

#[tokio::test]
async fn a_value_that_is_not_a_string_is_refused() {
    let core = lookup_core("lookup-refused").await;
    core.clusters.set_shell(search_path(&shells(&core.dir)));
    // The messaging layer refuses it before the lookup runs (spec 002).
    let (status, body) = look_up(&core, MAIN, json!(5)).await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Invalid request for 'look-up-terminal-shell': "),
        "{body}"
    );
}

#[tokio::test]
async fn a_lookup_during_the_shell_sync_waits_for_its_search_path() {
    let core = lookup_core("lookup-waits").await;
    let late = core.dir.join("late");
    fs::create_dir_all(&late).unwrap();
    script(&late, "lateshell", "exit 0\n");
    let shell = script(
        &core.dir,
        "syncshell",
        &format!(
            "sleep 1\nexport PATH={}:$PATH\neval \"$4\"\n",
            late.display()
        ),
    );
    let started = Instant::now();
    core.clusters.set_shell(ShellEnv::start_with(
        shell.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(10),
        core.log(),
    ));
    let answered = answer(&core, MAIN, "lateshell").await;
    assert!(started.elapsed() >= Duration::from_millis(900));
    assert_eq!(
        answered,
        json!({"shell": "lateshell", "path": late.join("lateshell").to_string_lossy()})
    );
}

/// Every file of `dir`, with its size and modification time.
fn snapshot(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current).unwrap().flatten() {
            let metadata = entry.metadata().unwrap();
            if metadata.is_dir() {
                pending.push(entry.path());
            } else {
                files.push((entry.path(), metadata.len(), metadata.modified().unwrap()));
            }
        }
    }
    files.sort();
    files
}

#[tokio::test]
async fn a_lookup_runs_nothing_writes_nothing_and_logs_no_answer() {
    let core = lookup_core("lookup-quiet").await;
    let bin = shells(&core.dir);
    let mark = core.dir.join("ran");
    script(&bin, "markshell", &format!("touch '{}'\n", mark.display()));
    core.clusters.set_shell(search_path(&bin));
    // The catalog has scanned: what it writes at startup is written.
    let before = snapshot(&core.data_dir);
    let by_path = bin.join("markshell").to_string_lossy().into_owned();
    answer(&core, MAIN, "markshell").await;
    answer(&core, MAIN, &by_path).await;
    assert!(!mark.exists(), "the lookup ran the shell");
    assert_eq!(snapshot(&core.data_dir), before);
    let lines = core.lines.lock().unwrap().clone();
    assert!(lines.iter().all(|line| !line.contains("markshell")));
}

#[tokio::test]
async fn the_empty_text_answers_the_default_shell_and_its_file() {
    let core = lookup_core("lookup-default").await;
    let env = search_path(&shells(&core.dir));
    let path = env.vars().await["PATH"].clone();
    core.clusters.set_shell(env);
    let shell = shell_of(None);
    let expected = match find_file(&shell, &path) {
        Some(file) => json!({"shell": shell, "path": file}),
        None => json!({"shell": shell}),
    };
    assert_eq!(answer(&core, MAIN, "").await, expected);
    // The settings of the store are not the text.
    assert!(core.stores.preferences().shell.is_none());
}

// The environment of a login shell for the terminals (specs/011-main-shell-env,
// contracts/login-environment.md)

/// A shell sync that ends at once, with `limit` for itself and every read.
async fn synced(dir: &Path, limit: Duration) -> (ShellEnv, Logged) {
    let sync = script(dir, "syncshell", "eval \"$4\"\n");
    let (log, logged) = log();
    let shell_env = ShellEnv::start_with(
        sync.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        limit,
        log,
    );
    shell_env.vars().await;
    (shell_env, logged)
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn read_pid(file: &Path) -> i32 {
    fs::read_to_string(file).unwrap().trim().parse().unwrap()
}

#[tokio::test]
async fn a_login_environment_is_the_shell_s_own_unmerged() {
    let dir = temp_dir("login-ok");
    // A shell sync whose shell adds a folder to PATH and a variable.
    let sync = script(
        &dir,
        "syncshell",
        "export FROM_SYNC=placeholder-sync\nexport PATH=/opt/sync/bin:$PATH\neval \"$4\"\n",
    );
    let (log, logged) = log();
    let shell_env = ShellEnv::start_with(
        sync.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(10),
        log,
    );
    let merged = shell_env.vars().await;
    assert_eq!(merged["FROM_SYNC"], "placeholder-sync");
    assert_eq!(merged["LANG"], "en_US.UTF-8");
    let shell = script(
        &dir,
        "loginshell",
        "export FROM_LOGIN=placeholder-login-secret\nexport PATH=/opt/login/bin:$PATH\nunset HOME\neval \"$4\"\n",
    );
    let shell = shell.to_string_lossy().into_owned();
    let read = shell_env.login_environment(&shell).await;
    assert_eq!(read.shell, shell);
    assert_eq!(read.error, None);
    assert_eq!(read.vars["FROM_LOGIN"], "placeholder-login-secret");
    // It starts on the core's own environment with the synced PATH, as the
    // Electron build starts it on its first `process.env`: the shell sync's
    // other variables and its LANG are not there.
    assert_eq!(
        read.vars["PATH"],
        "/opt/login/bin:/opt/sync/bin:/usr/bin:/bin"
    );
    assert!(!read.vars.contains_key("FROM_SYNC"));
    assert!(!read.vars.contains_key("LANG"));
    // Unmerged: what the shell unset stays unset, and the overrides are given
    // the base's values or removed.
    assert!(!read.vars.contains_key("HOME"));
    for name in [
        "ITERM_SHELL_INTEGRATION_INSTALLED",
        "TERM",
        "VSCODE_SHELL_INTEGRATION",
    ] {
        assert!(!read.vars.contains_key(name), "{name}");
    }
    let lines = logged.0.lock().unwrap().clone();
    assert_eq!(
        lines,
        [
            "🐚 Syncing shell environment",
            "[SHELL-SYNC]: Synced shell env"
        ]
    );
}

#[tokio::test]
async fn a_login_environment_that_cannot_be_read_is_the_base_and_the_reason() {
    let dir = temp_dir("login-fails");
    let (shell_env, logged) = synced(&dir, Duration::from_millis(500)).await;
    let base = shell_env.vars().await;
    let pid_file = dir.join("child.pid");
    let failing = [
        (
            "/no/such/shell".to_string(),
            "Failed to spawn /no/such/shell: {",
        ),
        (
            script(
                &dir,
                "failshell",
                "echo placeholder-failure-output >&2\nexit 1\n",
            )
            .to_string_lossy()
            .into_owned(),
            "Shell did not exit successfully: {",
        ),
        (
            script(&dir, "quietshell", "echo nothing\n")
                .to_string_lossy()
                .into_owned(),
            "Something has blocked the shell from producing the environment variables",
        ),
        (
            script(
                &dir,
                "hungshell",
                &format!("sleep 30 &\necho $! > '{}'\nwait\n", pid_file.display()),
            )
            .to_string_lossy()
            .into_owned(),
            "Resolving shell environment is taking very long. Please review your shell configuration: timeout: {",
        ),
    ];
    for (shell, reason) in failing {
        let read = shell_env.login_environment(&shell).await;
        assert_eq!(read.shell, shell);
        assert_eq!(read.vars, base, "{shell}");
        let error = read.error.unwrap();
        assert!(error.starts_with(reason), "{shell}: {error}");
    }
    // The hung shell's child went with it, before the read answered.
    assert!(
        !alive(read_pid(&pid_file)),
        "the shell's child was left running"
    );
    let lines = logged.0.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .all(|line| !line.contains("placeholder-failure-output") && !line.contains("Failed")),
        "{lines:?}"
    );
}

#[tokio::test]
async fn stop_kills_a_read_still_running_with_its_children() {
    let dir = temp_dir("login-stop");
    let (shell_env, _) = synced(&dir, Duration::from_secs(20)).await;
    let pid_file = dir.join("child.pid");
    let shell = script(
        &dir,
        "slowshell",
        &format!("sleep 30 &\necho $! > '{}'\nwait\n", pid_file.display()),
    );
    let reading = {
        let shell_env = shell_env.clone();
        let shell = shell.to_string_lossy().into_owned();
        tokio::spawn(async move { shell_env.login_environment(&shell).await })
    };
    let started = Instant::now();
    while !pid_file.exists() || fs::read_to_string(&pid_file).unwrap().trim().is_empty() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the shell never started"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let child = read_pid(&pid_file);
    assert!(alive(child));
    shell_env.stop();
    let read = tokio::time::timeout(Duration::from_secs(5), reading)
        .await
        .unwrap()
        .unwrap();
    assert!(read.error.is_some());
    let gone = Instant::now();
    while alive(child) {
        assert!(
            gone.elapsed() < Duration::from_secs(2),
            "the shell's child was left running"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn each_read_runs_the_shell_again() {
    let dir = temp_dir("login-again");
    let (shell_env, _) = synced(&dir, Duration::from_secs(10)).await;
    let count = dir.join("runs");
    let shell = script(
        &dir,
        "countshell",
        &format!("echo run >> '{}'\neval \"$4\"\n", count.display()),
    );
    let shell = shell.to_string_lossy().into_owned();
    shell_env.login_environment(&shell).await;
    shell_env.login_environment(&shell).await;
    assert_eq!(fs::read_to_string(&count).unwrap().lines().count(), 2);
}

#[tokio::test]
async fn a_read_asked_during_the_shell_sync_starts_after_it() {
    let dir = temp_dir("login-waits");
    let sync = script(
        &dir,
        "syncshell",
        "sleep 1\nexport PATH=/opt/sync/bin:$PATH\neval \"$4\"\n",
    );
    let (log, _) = log();
    let started = Instant::now();
    let shell_env = ShellEnv::start_with(
        sync.to_string_lossy().into_owned(),
        core_env(),
        "en-US".into(),
        Duration::from_secs(10),
        log,
    );
    let shell = script(&dir, "loginshell", "eval \"$4\"\n");
    let read = shell_env.login_environment(&shell.to_string_lossy()).await;
    assert!(started.elapsed() >= Duration::from_millis(900));
    // It started on the PATH the shell sync left.
    assert_eq!(read.vars["PATH"], "/opt/sync/bin:/usr/bin:/bin");
}

#[tokio::test]
async fn a_read_with_no_shell_named_follows_the_saved_setting() {
    let core = lookup_core("login-setting").await;
    let one = script(&core.dir, "shellone", "export WHICH=one\neval \"$4\"\n");
    let two = script(&core.dir, "shelltwo", "export WHICH=two\neval \"$4\"\n");
    for (shell, which) in [(&one, "one"), (&two, "two")] {
        let shell = shell.to_string_lossy().into_owned();
        core.stores.update(
            StoreName::User,
            json!({"preferences": {"syncKubeconfigEntries": [], "shell": shell}}),
        );
        let read = core
            .clusters
            .shell()
            .login_environment(&terminal_shell(&core.stores.preferences()))
            .await;
        assert_eq!(read.shell, shell);
        assert_eq!(read.vars["WHICH"], which);
    }
}
