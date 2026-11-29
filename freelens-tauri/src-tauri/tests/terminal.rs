/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The terminals of `specs/005-terminal-pty` through the channels of spec 002
//! (contracts/channels.md), with real shells in ptys.

mod fake_api;

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fake_api::{
    Context, FakeApi, FakeKubectl, Tls, User, temp_dir, write_fake_kubectl, write_kubeconfig,
};
use freelens_tauri::catalog::{Catalog, CatalogLog};
use freelens_tauri::cluster::Clusters;
use freelens_tauri::foundation::download::Trust;
use freelens_tauri::foundation::paths::BuildKind;
use freelens_tauri::foundation::shell_env::{Env, ShellEnv};
use freelens_tauri::frames::{self, Frames};
use freelens_tauri::kube_tools::access::Limits;
use freelens_tauri::kube_tools::kubectl::{Progress, Versions};
use freelens_tauri::kube_tools::{self, KubeTools, Paths};
use freelens_tauri::messaging::{Channels, Log, Messaging, routes};
use freelens_tauri::stores::{Machine, StoreName, Stores};
use freelens_tauri::terminal::Terminals;
use freelens_tauri::{Checks, register_core};
use http::{Method, Request, header};
use serde_json::{Value, json};

const MAIN: &str = "freelens-app://renderer.freelens.app";

pub struct TerminalCore {
    pub dir: PathBuf,
    pub catalog: Catalog,
    pub messaging: Messaging,
    pub stores: Stores,
    pub clusters: Clusters,
    pub terminals: Terminals,
    pub lines: Arc<Mutex<Vec<String>>>,
}

impl TerminalCore {
    fn frame(&self, index: usize) -> String {
        format!(
            "freelens-app://{}.renderer.freelens.app",
            self.cluster(index)
        )
    }

    fn cluster(&self, index: usize) -> String {
        let mut ids = self.catalog.cluster_ids();
        ids.sort();
        ids[index].clone()
    }
}

/// A core whose catalog holds two clusters, which no test here connects, with
/// `shell` as the shell setting and the core's environment with a short PATH.
async fn terminal_core(name: &str, shell: &str) -> TerminalCore {
    let dir = temp_dir(name);
    let kubeconfig = dir.join("kubeconfig");
    fs::write(
        &kubeconfig,
        json!({
            "apiVersion": "v1",
            "kind": "Config",
            "clusters": [
                {"name": "a", "cluster": {"server": "https://127.0.0.1:1"}},
                {"name": "b", "cluster": {"server": "https://127.0.0.1:2"}},
            ],
            "users": [{"name": "u", "user": {"token": "placeholder-token"}}],
            "contexts": [
                {"name": "first", "context": {"cluster": "a", "user": "u"}},
                {"name": "second", "context": {"cluster": "b", "user": "u"}},
            ],
            "current-context": "first",
        })
        .to_string(),
    )
    .unwrap();
    let data_dir = dir.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        data_dir.join("lens-user-store.json"),
        json!({"preferences": {"syncKubeconfigEntries": [{"filePath": kubeconfig}], "shell": shell}})
            .to_string(),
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
    assert_eq!(catalog.cluster_ids().len(), 2);
    let env: Env = HashMap::from([
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ("HOME".to_string(), dir.display().to_string()),
        ("PS1".to_string(), "$ ".to_string()),
    ]);
    core.clusters.set_shell(ShellEnv::ready(env));
    TerminalCore {
        dir,
        catalog,
        messaging: core.messaging,
        stores,
        clusters: core.clusters,
        terminals: core.terminals,
        lines,
    }
}

async fn post(core: &TerminalCore, origin: &str, path: &str, body: Value) -> (u16, Value) {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("{origin}{path}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string().into_bytes())
        .unwrap();
    let response = routes::handle(request, &core.catalog, &core.messaging).await;
    let body = serde_json::from_slice(response.body()).unwrap_or(Value::Null);
    (response.status().as_u16(), body)
}

async fn request(
    core: &TerminalCore,
    origin: &str,
    channel: &str,
    payload: Value,
) -> Result<Value, String> {
    let (status, body) = post(
        core,
        origin,
        "/ipc/request",
        json!({"channel": channel, "payload": payload}),
    )
    .await;
    if status == 200 {
        Ok(body["payload"].clone())
    } else {
        Err(body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_string())
    }
}

async fn send(core: &TerminalCore, origin: &str, channel: &str, payload: Value) {
    let (status, body) = post(
        core,
        origin,
        "/ipc/messages",
        json!({"messages": [{"channel": channel, "payload": payload}]}),
    )
    .await;
    assert_eq!(status, 204, "{body}");
}

/// A view's poll, which keeps its cursor.
struct Poller {
    origin: String,
    session: String,
    after: u64,
}

impl Poller {
    fn new(origin: &str, session: &str) -> Self {
        Self {
            origin: origin.into(),
            session: session.into(),
            after: 0,
        }
    }

    /// The terminal messages that came, waiting at most `wait`.
    async fn poll(&mut self, core: &TerminalCore, wait: Duration) -> Vec<Value> {
        let request = Request::builder()
            .method(Method::POST)
            .uri(format!("{}/ipc/poll", self.origin))
            .header(header::CONTENT_TYPE, "application/json")
            .body(
                json!({"session": self.session, "after": self.after})
                    .to_string()
                    .into_bytes(),
            )
            .unwrap();
        match tokio::time::timeout(
            wait,
            routes::handle(request, &core.catalog, &core.messaging),
        )
        .await
        {
            Ok(response) => {
                let body: Value = serde_json::from_slice(response.body()).unwrap();
                let messages = body["messages"].as_array().unwrap().clone();
                if let Some(last) = messages.last() {
                    self.after = last["seq"].as_u64().unwrap();
                }
                messages
                    .into_iter()
                    .filter(|message| message["channel"] == "terminal:server-message")
                    .map(|message| message["payload"].clone())
                    .collect()
            }
            Err(_) => Vec::new(),
        }
    }

    /// Opens the view's queue.
    async fn open(&mut self, core: &TerminalCore) {
        self.poll(core, Duration::from_millis(100)).await;
    }

    /// The messages of terminal `id` until one of its outputs holds `needle`.
    async fn until(&mut self, core: &TerminalCore, id: &str, needle: &str) -> Vec<Value> {
        let started = Instant::now();
        let mut seen = Vec::new();
        loop {
            let text = output(&seen, id);
            if text.contains(needle) {
                return seen;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "{needle:?} never came; got {text:?} and {seen:?}"
            );
            seen.extend(
                self.poll(core, Duration::from_millis(500))
                    .await
                    .into_iter()
                    .filter(|message| message["id"] == id),
            );
        }
    }
}

/// The stdout of terminal `id` in `messages`, joined.
fn output(messages: &[Value], id: &str) -> String {
    messages
        .iter()
        .filter(|message| message["id"] == id && message["type"] == "stdout")
        .map(|message| message["text"].as_str().unwrap().to_string())
        .collect()
}

async fn standalone_token(core: &TerminalCore, id: &str) -> String {
    request(core, MAIN, "app:standalone-shell-api", json!(id))
        .await
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

async fn open_standalone(core: &TerminalCore, id: &str) -> Result<Value, String> {
    let token = standalone_token(core, id).await;
    request(
        core,
        MAIN,
        "terminal:open",
        json!({"id": id, "type": "standalone", "shellToken": token}),
    )
    .await
}

async fn stdin(core: &TerminalCore, origin: &str, id: &str, data: &str) {
    send(
        core,
        origin,
        "terminal:client-message",
        json!({"id": id, "message": {"type": "stdin", "data": data}}),
    )
    .await;
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The pid a shell printed as `P<pid>Q` on a line of its own.
fn printed_pid(text: &str) -> i32 {
    let end = text.find("Q\r\n").unwrap();
    let start = text[..end].rfind('P').unwrap() + 1;
    text[start..end].parse().unwrap()
}

// The token channels (contracts/channels.md, "The token channels")

#[tokio::test]
async fn a_token_is_handed_only_to_the_view_whose_terminals_it_opens() {
    let core = terminal_core("terminal-tokens", "/bin/sh").await;
    let (one, two) = (core.cluster(0), core.cluster(1));
    let standalone = standalone_token(&core, "tab").await;
    assert_eq!(standalone.len(), 172);
    let cluster = request(
        &core,
        &core.frame(0),
        "cluster:shell-api",
        json!([one, "tab"]),
    )
    .await
    .unwrap();
    assert_eq!(cluster.as_str().unwrap().len(), 172);

    for (origin, channel, payload) in [
        (MAIN.to_string(), "cluster:shell-api", json!([one, "tab"])),
        (core.frame(0), "cluster:shell-api", json!([two, "tab"])),
        (core.frame(0), "app:standalone-shell-api", json!("tab")),
    ] {
        let refused = request(&core, &origin, channel, payload).await.unwrap_err();
        assert_eq!(
            refused,
            format!("{channel} is answered only for the sending view's own terminals")
        );
    }
}

// Opening (contracts/channels.md, "Opening")

#[tokio::test]
async fn an_open_without_its_own_valid_token_is_refused() {
    let core = terminal_core("terminal-refusals", "/bin/sh").await;
    let one = core.cluster(0);
    let refused = |result: Result<Value, String>| {
        assert_eq!(result.unwrap_err(), "Invalid shell request");
    };
    // No token, an unknown token.
    refused(
        request(
            &core,
            MAIN,
            "terminal:open",
            json!({"id": "t", "type": "standalone"}),
        )
        .await,
    );
    refused(
        request(
            &core,
            MAIN,
            "terminal:open",
            json!({"id": "t", "type": "standalone", "shellToken": "AAAA"}),
        )
        .await,
    );
    // A token for another tab.
    let other = standalone_token(&core, "other").await;
    refused(
        request(
            &core,
            MAIN,
            "terminal:open",
            json!({"id": "t", "type": "standalone", "shellToken": other}),
        )
        .await,
    );
    // A cluster terminal from the main window, a standalone one from a frame.
    let token = standalone_token(&core, "t").await;
    refused(
        request(
            &core,
            MAIN,
            "terminal:open",
            json!({"id": "t", "shellToken": token}),
        )
        .await,
    );
    let frame_token = request(
        &core,
        &core.frame(0),
        "cluster:shell-api",
        json!([one, "t"]),
    )
    .await
    .unwrap();
    refused(
        request(
            &core,
            &core.frame(0),
            "terminal:open",
            json!({"id": "t", "type": "standalone", "shellToken": frame_token}),
        )
        .await,
    );
    // A node terminal without its node.
    let frame_token = request(
        &core,
        &core.frame(0),
        "cluster:shell-api",
        json!([one, "n"]),
    )
    .await
    .unwrap();
    refused(
        request(
            &core,
            &core.frame(0),
            "terminal:open",
            json!({"id": "n", "type": "node", "shellToken": frame_token}),
        )
        .await,
    );
    // A token handed to a frame used by another frame.
    let token = request(
        &core,
        &core.frame(0),
        "cluster:shell-api",
        json!([one, "x"]),
    )
    .await
    .unwrap();
    refused(
        request(
            &core,
            &core.frame(1),
            "terminal:open",
            json!({"id": "x", "shellToken": token}),
        )
        .await,
    );
    // A spent token.
    let token = standalone_token(&core, "s").await;
    let open = json!({"id": "s", "type": "standalone", "shellToken": token});
    request(&core, MAIN, "terminal:open", open.clone())
        .await
        .unwrap();
    refused(request(&core, MAIN, "terminal:open", open).await);
    core.terminals.stop_all();
}

// Data (contracts/channels.md, "Data")

#[tokio::test]
async fn a_terminal_echoes_its_input_to_its_own_view_and_reports_its_exit() {
    let core = terminal_core("terminal-echo", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    let mut frame = Poller::new(&core.frame(0), "frame");
    main.open(&core).await;
    frame.open(&core).await;
    assert_eq!(open_standalone(&core, "tab").await, Ok(Value::Null));
    // The view holds its input until the terminal is ready, as the
    // Electron build's does: the core drops what comes before.
    let mut seen = main.until(&core, "tab", "$ ").await;
    stdin(&core, MAIN, "tab", "echo hi-$((40 + 2)); exit 3\r").await;
    seen.extend(
        main.until(&core, "tab", "[Process exited with code 3]")
            .await,
    );
    let text = output(&seen, "tab");
    assert!(text.contains("hi-42"), "{text:?}");
    assert!(
        seen.iter().any(|message| message["type"] == "status"
            && message["data"]["message"] == "Starting shell ...")
    );
    assert!(
        frame
            .poll(&core, Duration::from_millis(300))
            .await
            .is_empty()
    );
    // The exit forgot it: a message for it does nothing.
    stdin(&core, MAIN, "tab", "echo again\r").await;
    let lines = core.lines.lock().unwrap().clone();
    assert!(lines.iter().any(|line| line.contains("exited with code 3")));
    assert!(lines.iter().all(|line| !line.contains("hi-42")));
}

#[tokio::test]
async fn a_second_open_of_a_running_tab_resumes_it() {
    let core = terminal_core("terminal-resume", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    main.until(&core, "tab", "$ ").await;
    stdin(&core, MAIN, "tab", "echo first-$((1 + 1))\r").await;
    main.until(&core, "tab", "first-2").await;
    // The page reloads: a new session, a new token, the same tab.
    let mut reloaded = Poller::new(MAIN, "reloaded");
    reloaded.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    let seen = reloaded.until(&core, "tab", "$ ").await;
    assert_eq!(seen[0]["type"], "connected");
    stdin(&core, MAIN, "tab", "echo second-$((2 + 1))\r").await;
    reloaded.until(&core, "tab", "second-3").await;
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_close_ends_the_shell() {
    let core = terminal_core("terminal-close", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    main.until(&core, "tab", "$ ").await;
    stdin(&core, MAIN, "tab", "printf 'P%sQ\\n' $$\r").await;
    let seen = main.until(&core, "tab", "Q\r\n").await;
    let pid = printed_pid(&output(&seen, "tab"));
    assert!(alive(pid));
    send(&core, MAIN, "terminal:close", json!({"id": "tab"})).await;
    let started = Instant::now();
    while alive(pid) {
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the shell outlived its close"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(core.terminals.pids().is_empty());
}

#[tokio::test]
async fn a_message_for_a_terminal_of_another_view_is_dropped() {
    let core = terminal_core("terminal-other-view", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    main.until(&core, "tab", "$ ").await;
    stdin(&core, &core.frame(0), "tab", "echo from-$((6 * 7))-frame\r").await;
    send(
        &core,
        &core.frame(0),
        "terminal:close",
        json!({"id": "tab"}),
    )
    .await;
    let seen = main.poll(&core, Duration::from_millis(500)).await;
    assert!(!output(&seen, "tab").contains("from-42-frame"));
    assert_eq!(core.terminals.pids().len(), 1);
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_shell_that_cannot_start_fails_its_terminal_only() {
    let core = terminal_core("terminal-missing-shell", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "good").await.unwrap();
    main.until(&core, "good", "$ ").await;
    core.stores.update(
        StoreName::User,
        json!({"preferences": {"syncKubeconfigEntries": [], "shell": "/nonexistent/shell"}}),
    );
    open_standalone(&core, "bad").await.unwrap();
    // The read of its environment fails first, as in the Electron build, then
    // the open.
    let opened = |message: &Value| {
        message["id"] == "bad"
            && message["data"]["message"]
                .as_str()
                .is_some_and(|text| text.starts_with("Failed to open the shell session: "))
    };
    let started = Instant::now();
    let mut seen = Vec::new();
    while !seen.iter().any(opened) {
        assert!(started.elapsed() < Duration::from_secs(10), "{seen:?}");
        seen.extend(main.poll(&core, Duration::from_millis(500)).await);
    }
    let errors: Vec<_> = seen
        .iter()
        .filter(|message| message["id"] == "bad" && message["data"]["level"] == "error")
        .map(|message| message["data"]["message"].as_str().unwrap().to_string())
        .collect();
    assert!(
        errors[0].starts_with("Failed to spawn /nonexistent/shell: "),
        "{errors:?}"
    );
    assert!(
        errors
            .last()
            .unwrap()
            .starts_with("Failed to open the shell session: ")
    );
    stdin(&core, MAIN, "good", "echo still-$((3 * 3))\r").await;
    main.until(&core, "good", "still-9").await;
    assert_eq!(core.terminals.pids().len(), 1);
    core.terminals.stop_all();
}

#[tokio::test]
async fn no_token_reaches_the_log() {
    let core = terminal_core("terminal-log", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    let token = standalone_token(&core, "tab").await;
    request(
        &core,
        MAIN,
        "terminal:open",
        json!({"id": "tab", "type": "standalone", "shellToken": token}),
    )
    .await
    .unwrap();
    main.until(&core, "tab", "$ ").await;
    let lines = core.lines.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("Terminal: opening"))
    );
    assert!(lines.iter().all(|line| !line.contains(&token)));
    core.terminals.stop_all();
}

// A standalone terminal of a real shell (User Story 3; contracts/environment.md)

/// A home whose startup files export a marker and put `fakebin`, with a
/// kubectl of the user's own, first on `PATH`.
fn user_home(dir: &std::path::Path) -> (PathBuf, PathBuf) {
    let home = dir.join("home");
    let fakebin = dir.join("fakebin");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&fakebin).unwrap();
    let kubectl = fakebin.join("kubectl");
    fs::write(&kubectl, "#!/bin/sh\necho fake\n").unwrap();
    fs::set_permissions(
        &kubectl,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    for (file, shell) in [(".zprofile", "zsh"), (".bash_profile", "bash")] {
        fs::write(
            home.join(file),
            format!(
                "export FROM_PROFILE={shell}-ok\nexport PATH=\"{}:$PATH\"\n",
                fakebin.display()
            ),
        )
        .unwrap();
    }
    (home, fakebin)
}

async fn a_standalone_terminal_of(shell: &str, name: &str) {
    let core = terminal_core(name, shell).await;
    let (home, fakebin) = user_home(&core.dir);
    let env: Env = HashMap::from([
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ("HOME".to_string(), home.display().to_string()),
        ("ZDOTDIR".to_string(), home.display().to_string()),
    ]);
    core.clusters.set_shell(ShellEnv::ready(env));
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    let mut seen = Vec::new();
    while output(&seen, "tab").is_empty() {
        seen.extend(main.poll(&core, Duration::from_millis(500)).await);
    }
    stdin(
        &core,
        MAIN,
        "tab",
        "printf 'V%sV\\n' \"$FROM_PROFILE\"; printf 'K%sK\\n' \"$(command -v kubectl)\"; printf 'D%sD\\n' \"$PWD\"; printf 'L%sL\\n' \"${PATH##*:}\"\r",
    )
    .await;
    let text = output(&main.until(&core, "tab", "L\r\n").await, "tab");
    let shell_name = std::path::Path::new(shell)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(text.contains(&format!("V{shell_name}-okV")), "{text:?}");
    assert!(
        text.contains(&format!("K{}/kubectlK", fakebin.display())),
        "{text:?}"
    );
    // zsh gives the physical path of /var, /private/var.
    let physical = fs::canonicalize(&home).unwrap();
    assert!(
        text.contains(&format!("D{}D", home.display()))
            || text.contains(&format!("D{}D", physical.display())),
        "{text:?}"
    );
    let data_dir = core.stores.data_dir().to_path_buf();
    let bundled =
        freelens_tauri::foundation::paths::Environment::current(&data_dir).bundled_binaries();
    assert!(
        text.contains(&format!("L{}L", bundled.display())),
        "{text:?}"
    );
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_standalone_zsh_is_the_user_s_login_shell_with_the_bundled_tools_last() {
    a_standalone_terminal_of("/bin/zsh", "terminal-standalone-zsh").await;
}

#[tokio::test]
async fn a_standalone_bash_is_the_user_s_login_shell_with_the_bundled_tools_last() {
    a_standalone_terminal_of("/bin/bash", "terminal-standalone-bash").await;
}

// Cluster terminals (User Story 1; contracts/environment.md)

/// One connected cluster at the fake API server, with a fake kubectl as the
/// bundled one, and the terminals of the core.
struct ClusterTerminals {
    core: TerminalCore,
    api: FakeApi,
    frames: Frames,
    tools: KubeTools,
}

impl ClusterTerminals {
    fn id(&self) -> String {
        self.core.cluster(0)
    }

    fn frame(&self) -> String {
        self.core.frame(0)
    }

    /// Sets the cluster's own preferences in the cluster store.
    fn set_cluster_preferences(&self, preferences: Value) {
        let id = self.id();
        let mut model = self.core.stores.model(StoreName::Cluster);
        for entry in model["clusters"].as_array_mut().unwrap() {
            if entry["id"] == id.as_str() {
                entry["preferences"] = preferences.clone();
            }
        }
        assert!(self.core.stores.update(StoreName::Cluster, model));
    }

    /// Sets the terminal's shell in the user store, keeping the rest.
    fn set_shell(&self, shell: &str) {
        let mut model = self.core.stores.model(StoreName::User);
        model["preferences"]["shell"] = json!(shell);
        assert!(self.core.stores.update(StoreName::User, model));
    }
}

async fn cluster_terminals(name: &str, shell: &str, base: Env) -> ClusterTerminals {
    cluster_terminals_of(name, shell, base, &["a"]).await
}

/// `cluster_terminals` with a connected cluster per context, each at the
/// fake API server.
async fn cluster_terminals_of(
    name: &str,
    shell: &str,
    base: Env,
    contexts: &[&str],
) -> ClusterTerminals {
    let dir = temp_dir(name);
    let api = FakeApi::start(Tls::None, &dir).await;
    let kubeconfig = dir.join("kubeconfig");
    let contexts: Vec<Context> = contexts
        .iter()
        .map(|context| Context::new(context, &api, User::Token(fake_api::TOKEN.into())))
        .collect();
    write_kubeconfig(&kubeconfig, Some(&api), &contexts);
    let data_dir = dir.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        data_dir.join("lens-user-store.json"),
        json!({"preferences": {"syncKubeconfigEntries": [{"filePath": kubeconfig}], "shell": shell}})
            .to_string(),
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
    let mut channels = Channels::with_log(Arc::clone(&log));
    let frames = frames::register(&mut channels, catalog.clone(), Arc::clone(&log)).unwrap();
    let clusters = Clusters::new(&catalog, channels.sender(), Arc::clone(&log));
    clusters.set_shell(ShellEnv::ready(base));
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    write_fake_kubectl(&bin, "kubectl", &FakeKubectl::of("v1.37.2", "{}"));
    let temp = dir.join("tmp");
    fs::create_dir_all(&temp).unwrap();
    // `1.37` of the fake API server maps to the bundled `1.37.2`.
    let versions = Versions::new(
        vec![("1.37".into(), "1.37.2".into())],
        json!({"1.37.2": {"darwin/arm64": {"url": "u", "sha256": "pin-of-the-bundled"}}}),
        "1.37.2",
    );
    let tools = KubeTools::with(
        &clusters,
        &catalog,
        &stores,
        Arc::clone(&log),
        Paths { bundled: bin, temp },
        versions,
        Trust::Platform,
        Limits::default(),
    );
    kube_tools::register_channels(&mut channels, &tools).unwrap();
    let terminals = Terminals::new(
        &clusters,
        &tools,
        &stores,
        &catalog,
        channels.sender(),
        Arc::clone(&log),
        "0.1.0",
    );
    terminals.register(&mut channels).unwrap();
    catalog.start();
    tokio::time::timeout(Duration::from_secs(10), catalog.scanned())
        .await
        .unwrap();
    api.serve_a_cluster();
    for id in catalog.cluster_ids() {
        clusters.connection(&id).unwrap().activate(false).await;
        assert!(!clusters.state(&id).unwrap().disconnected);
    }
    ClusterTerminals {
        core: TerminalCore {
            dir,
            catalog,
            messaging: channels.build(),
            stores,
            clusters,
            terminals,
            lines,
        },
        api,
        frames,
        tools,
    }
}

async fn open_cluster_terminal(core: &TerminalCore, origin: &str, cluster: &str, id: &str) {
    let token = request(core, origin, "cluster:shell-api", json!([cluster, id]))
        .await
        .unwrap();
    request(
        core,
        origin,
        "terminal:open",
        json!({"id": id, "shellToken": token}),
    )
    .await
    .unwrap();
}

/// The messages of terminal `id` until its first output.
async fn until_output(core: &TerminalCore, poller: &mut Poller, id: &str) -> Vec<Value> {
    let started = Instant::now();
    let mut seen = Vec::new();
    while output(&seen, id).is_empty() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "no output; got {seen:?}"
        );
        seen.extend(
            poller
                .poll(core, Duration::from_millis(500))
                .await
                .into_iter()
                .filter(|message| message["id"] == id),
        );
    }
    seen
}

/// The status lines of `level` in `messages`, in order.
fn statuses(messages: &[Value], level: &str) -> Vec<String> {
    messages
        .iter()
        .filter(|message| message["type"] == "status" && message["data"]["level"] == level)
        .map(|message| message["data"]["message"].as_str().unwrap().to_string())
        .collect()
}

/// The values the shell of terminal `id` gives `expressions`, each printed
/// between `@@` marks that its command line does not hold.
async fn shell_values(
    core: &TerminalCore,
    poller: &mut Poller,
    origin: &str,
    id: &str,
    expressions: &[(&str, &str)],
) -> HashMap<String, String> {
    let mut command: String = expressions
        .iter()
        .map(|(name, expression)| format!("printf '@@%s=%s@@\\n' {name} \"{expression}\"; "))
        .collect();
    command.push_str("printf '@@%s=%s@@\\n' END done\r");
    stdin(core, origin, id, &command).await;
    let text = output(&poller.until(core, id, "@@END=done@@").await, id);
    let mut values = HashMap::new();
    for part in text.split("@@") {
        if let Some((name, value)) = part.split_once('=')
            && expressions.iter().any(|(wanted, _)| *wanted == name)
        {
            values.insert(name.to_string(), value.to_string());
        }
    }
    values
}

/// The expressions every cluster terminal is checked with.
const CLUSTER_EXPRESSIONS: [(&str, &str); 11] = [
    ("FIRST", "${PATH%%:*}"),
    ("LAST", "${PATH##*:}"),
    // The entries of the tools, each once; the user's own repeats stay, as
    // in the Electron build.
    (
        "TOOLS",
        "$(printf %s \"$PATH\" | tr : '\\n' | grep -cxF -e \"${PATH%%:*}\" -e \"${PATH##*:}\")",
    ),
    ("KUBECONFIG", "$KUBECONFIG"),
    ("KUBECONFIGS", "$(env | grep -ic '^kubeconfig=')"),
    ("CACHE", "$KUBECACHEDIR"),
    ("SECRET", "${FREELENS_PROXY_TOKEN:+set}"),
    ("HTTPS", "$HTTPS_PROXY"),
    ("NOPROXY", "$NO_PROXY"),
    ("CWD", "$PWD"),
    ("TERMINAL", "$PTYSHELL $TERM_PROGRAM $TERM"),
];

/// Checks the values of CLUSTER_EXPRESSIONS against the cluster's tools and
/// access, with `work` as the cluster's `terminalCWD`.
async fn check_cluster_values(
    cluster: &ClusterTerminals,
    values: &HashMap<String, String>,
    shell: &str,
    work: &std::path::Path,
) {
    let id = cluster.id();
    let tools = cluster
        .tools
        .for_cluster(&id, &Progress::default())
        .await
        .unwrap();
    let access = cluster.tools.proxies().paths(&id);
    let value = |name: &str| values.get(name).map(String::as_str).unwrap_or("<none>");
    assert_eq!(
        value("FIRST"),
        tools.path_prefix[0].display().to_string(),
        "{values:?}"
    );
    assert_eq!(
        value("LAST"),
        tools.path_suffix.last().unwrap().display().to_string(),
        "{values:?}"
    );
    assert_eq!(value("TOOLS"), "2", "{values:?}");
    assert_eq!(value("KUBECONFIG"), access.kubeconfig.display().to_string());
    assert_eq!(value("KUBECONFIGS"), "1", "{values:?}");
    assert_eq!(value("CACHE"), access.cache.display().to_string());
    assert_eq!(value("SECRET"), "set");
    assert_eq!(value("HTTPS"), "http://proxy.test:3128");
    assert_eq!(value("NOPROXY"), "localhost,127.0.0.1,.corp");
    let physical = fs::canonicalize(work).unwrap();
    assert!(
        value("CWD") == work.display().to_string()
            || value("CWD") == physical.display().to_string(),
        "{values:?}"
    );
    assert_eq!(
        value("TERMINAL"),
        format!("{shell} Freelens xterm-256color")
    );
}

/// The base environment of a cluster terminal: the user's home, a variable
/// naming a kubeconfig in another case, and a `NO_PROXY` of the user's.
fn cluster_base(home: &std::path::Path, zdotdir: Option<&std::path::Path>) -> Env {
    let mut env: Env = HashMap::from([
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ("HOME".to_string(), home.display().to_string()),
        ("KubeConfig".to_string(), "/user/mixed-case".to_string()),
        ("NO_PROXY".to_string(), ".corp".to_string()),
    ]);
    if let Some(zdotdir) = zdotdir {
        env.insert("ZDOTDIR".to_string(), zdotdir.display().to_string());
    }
    env
}

/// The user's PATH and KUBECONFIG, as a profile sets them: a directory of its
/// own first and a repeated `/usr/bin` last.
fn profile_lines(fakebin: &std::path::Path) -> String {
    format!(
        "export KUBECONFIG=/user/own\nexport PATH=\"{}:$PATH:/usr/bin\"\n",
        fakebin.display()
    )
}

const CLUSTER_STATUSES: [&str; 4] = [
    "Starting cluster proxy ...",
    "Checking kubectl v1.37.2 ...",
    "Resolving shell environment ...",
    "Starting shell ...",
];

#[tokio::test]
async fn a_cluster_bash_has_the_cluster_s_access_and_the_tools_around_the_user_s_path() {
    let dir = temp_dir("terminal-cluster-bash-home");
    let home = dir.join("home");
    let fakebin = dir.join("fakebin");
    let work = dir.join("work");
    for path in [&home, &fakebin, &work] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(
        home.join(".bash_profile"),
        format!(
            "export FROM_PROFILE=bash-ok\nPROFILE_LOCAL=sourced\n{}",
            profile_lines(&fakebin)
        ),
    )
    .unwrap();
    let cluster = cluster_terminals(
        "terminal-cluster-bash",
        "/bin/bash",
        cluster_base(&home, None),
    )
    .await;
    cluster.set_cluster_preferences(json!({
        "terminalCWD": work,
        "httpsProxy": "http://proxy.test:3128",
    }));
    let core = &cluster.core;
    let frame = cluster.frame();
    let mut poller = Poller::new(&frame, "frame");
    poller.open(core).await;
    open_cluster_terminal(core, &frame, &cluster.id(), "one").await;
    let seen = until_output(core, &mut poller, "one").await;
    assert_eq!(statuses(&seen, "info"), CLUSTER_STATUSES);
    assert!(statuses(&seen, "error").is_empty(), "{seen:?}");

    let mut expressions = CLUSTER_EXPRESSIONS.to_vec();
    expressions.push(("PROFILE", "$FROM_PROFILE ${PROFILE_LOCAL-none}"));
    let values = shell_values(core, &mut poller, &frame, "one", &expressions).await;
    check_cluster_values(&cluster, &values, "/bin/bash", &work).await;
    // The profile's own, unexported variables too: the init script sourced it.
    assert_eq!(values["PROFILE"], "bash-ok sourced");

    // The next open reads the shell setting again and writes the init scripts
    // again, as the Electron build does.
    let scripts = cluster.tools.kubectl(&cluster.id()).dir().to_path_buf();
    fs::write(scripts.join(".bash_set_path"), "exit 7\n").unwrap();
    cluster.set_shell("/bin/zsh");
    open_cluster_terminal(core, &frame, &cluster.id(), "two").await;
    let seen = until_output(core, &mut poller, "two").await;
    // The environment of zsh is not cached yet.
    assert_eq!(statuses(&seen, "info"), CLUSTER_STATUSES);
    let values = shell_values(
        core,
        &mut poller,
        &frame,
        "two",
        &[("SHELL_OF", "$PTYSHELL")],
    )
    .await;
    assert_eq!(values["SHELL_OF"], "/bin/zsh");
    assert!(
        fs::read_to_string(scripts.join(".bash_set_path"))
            .unwrap()
            .starts_with("# freelens-initscript v4\n")
    );

    // A third bash terminal finds its environment cached.
    cluster.set_shell("/bin/bash");
    open_cluster_terminal(core, &frame, &cluster.id(), "three").await;
    let seen = until_output(core, &mut poller, "three").await;
    assert_eq!(
        statuses(&seen, "info"),
        [
            CLUSTER_STATUSES[0],
            CLUSTER_STATUSES[1],
            CLUSTER_STATUSES[3]
        ]
    );
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_cluster_zsh_reads_the_user_s_startup_files_from_the_init_scripts() {
    let dir = temp_dir("terminal-cluster-zsh-home");
    let home = dir.join("home");
    let zdotdir = home.join(".config/zsh");
    let fakebin = dir.join("fakebin");
    let work = dir.join("work");
    for path in [&zdotdir, &fakebin, &work] {
        fs::create_dir_all(path).unwrap();
    }
    for (file, variable) in [
        (".zshenv", "Z_ENV"),
        (".zlogin", "Z_LOGIN"),
        (".zshrc", "Z_RC"),
    ] {
        fs::write(zdotdir.join(file), format!("export {variable}=1\n")).unwrap();
    }
    fs::write(
        zdotdir.join(".zprofile"),
        format!("export Z_PROFILE=1\n{}", profile_lines(&fakebin)),
    )
    .unwrap();
    let cluster = cluster_terminals(
        "terminal-cluster-zsh",
        "/bin/zsh",
        cluster_base(&home, Some(&zdotdir)),
    )
    .await;
    cluster.set_cluster_preferences(json!({
        "terminalCWD": work,
        "httpsProxy": "http://proxy.test:3128",
    }));
    let core = &cluster.core;
    let frame = cluster.frame();
    let mut poller = Poller::new(&frame, "frame");
    poller.open(core).await;
    open_cluster_terminal(core, &frame, &cluster.id(), "one").await;
    let seen = until_output(core, &mut poller, "one").await;
    assert_eq!(statuses(&seen, "info"), CLUSTER_STATUSES);

    let mut expressions = CLUSTER_EXPRESSIONS.to_vec();
    expressions.extend([
        ("STARTUP", "$Z_ENV$Z_PROFILE$Z_LOGIN$Z_RC"),
        ("OLD", "${OLD_ZDOTDIR-unset}"),
        ("ZDOTDIR", "$ZDOTDIR"),
        ("NO_UPDATE", "$DISABLE_AUTO_UPDATE"),
    ]);
    let values = shell_values(core, &mut poller, &frame, "one", &expressions).await;
    check_cluster_values(&cluster, &values, "/bin/zsh", &work).await;
    assert_eq!(values["STARTUP"], "1111");
    assert_eq!(values["OLD"], "unset");
    assert_eq!(values["ZDOTDIR"], zdotdir.display().to_string());
    assert_eq!(values["NO_UPDATE"], "true");
    core.terminals.stop_all();
}

#[tokio::test]
async fn init_scripts_that_cannot_be_written_leave_bash_without_them() {
    let dir = temp_dir("terminal-cluster-norc-home");
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    // An unexported variable reaches the shell only if it sources the profile.
    fs::write(home.join(".bash_profile"), "PROFILE_LOCAL=sourced\n").unwrap();
    let cluster = cluster_terminals(
        "terminal-cluster-norc",
        "/bin/bash",
        cluster_base(&home, None),
    )
    .await;
    // A file where the directory of the scripts goes.
    let scripts = cluster.tools.kubectl(&cluster.id()).dir().to_path_buf();
    fs::create_dir_all(scripts.parent().unwrap()).unwrap();
    fs::write(&scripts, "").unwrap();
    let core = &cluster.core;
    let frame = cluster.frame();
    let mut poller = Poller::new(&frame, "frame");
    poller.open(core).await;
    open_cluster_terminal(core, &frame, &cluster.id(), "one").await;
    let seen = until_output(core, &mut poller, "one").await;
    let errors = statuses(&seen, "error");
    // The preparation of kubectl fails on the same directory first, as spec
    // 010's does, and falls back to the bundled one.
    let last = errors.last().unwrap();
    assert!(
        last.starts_with("Failed to write the shell init scripts for kubectl v1.37.2 (")
            && last.ends_with(") - starting the shell without them"),
        "{errors:?}"
    );
    let access = cluster.tools.proxies().paths(&cluster.id());
    let values = shell_values(
        core,
        &mut poller,
        &frame,
        "one",
        &[
            ("PROFILE", "${PROFILE_LOCAL-none}"),
            ("KUBECONFIG", "$KUBECONFIG"),
        ],
    )
    .await;
    assert_eq!(values["PROFILE"], "none");
    assert_eq!(
        values["KUBECONFIG"],
        access.kubeconfig.display().to_string()
    );
    core.terminals.stop_all();
}

/// The pid of terminal `id`'s shell, which it prints.
async fn shell_pid(core: &TerminalCore, poller: &mut Poller, origin: &str, id: &str) -> i32 {
    stdin(core, origin, id, "printf 'P%sQ\\n' $$\r").await;
    let seen = poller.until(core, id, "Q\r\n").await;
    printed_pid(&output(&seen, id))
}

async fn until_dead(pids: &[i32], within: Duration) {
    let started = Instant::now();
    while pids.iter().any(|pid| alive(*pid)) {
        assert!(
            started.elapsed() < within,
            "a shell outlived its cluster's disconnect"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_cluster_s_disconnect_or_removal_ends_its_terminals_only() {
    let dir = temp_dir("terminal-disconnect-home");
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let mut base = cluster_base(&home, None);
    base.insert("PS1".into(), "$ ".into());
    let cluster = cluster_terminals("terminal-disconnect", "/bin/sh", base).await;
    let core = &cluster.core;
    let (id, frame) = (cluster.id(), cluster.frame());
    let mut frame_poller = Poller::new(&frame, "frame");
    let mut main = Poller::new(MAIN, "main");
    frame_poller.open(core).await;
    main.open(core).await;
    open_standalone(core, "alone").await.unwrap();
    until_output(core, &mut main, "alone").await;
    let alone = shell_pid(core, &mut main, MAIN, "alone").await;

    let mut pids = Vec::new();
    for tab in ["one", "two"] {
        open_cluster_terminal(core, &frame, &id, tab).await;
        until_output(core, &mut frame_poller, tab).await;
        pids.push(shell_pid(core, &mut frame_poller, &frame, tab).await);
    }
    // `deactivate-cluster`.
    core.clusters.deactivate(&id, &cluster.frames);
    until_dead(&pids, Duration::from_secs(2)).await;
    assert!(alive(alone));
    assert_eq!(core.terminals.pids(), [alone as u32]);

    // Connected again, then removed from its kubeconfig file.
    core.clusters.connection(&id).unwrap().activate(false).await;
    open_cluster_terminal(core, &frame, &id, "three").await;
    until_output(core, &mut frame_poller, "three").await;
    let three = shell_pid(core, &mut frame_poller, &frame, "three").await;
    let (kubeconfig, _) = core.clusters.kubeconfig_of(&id).unwrap();
    fs::write(&kubeconfig, "apiVersion: v1\nkind: Config\ncontexts: []\n").unwrap();
    until_dead(&[three], Duration::from_secs(5)).await;
    assert!(alive(alone));
    core.terminals.stop_all();
}

// The life of a terminal (User Story 2; research R3, R12)
//
// pc/main/shell-session/session-identity.test.ts and
// pc/main/start-main-application/runnables/clean-up-shell-sessions.test.ts
// (research R17).

/// The ids of the terminals whose messages `messages` hold.
fn ids_of(messages: &[Value]) -> std::collections::BTreeSet<String> {
    messages
        .iter()
        .map(|message| message["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn five_terminals_each_reach_only_their_own_view_and_close_alone() {
    let dir = temp_dir("terminal-five-home");
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let mut base = cluster_base(&home, None);
    base.insert("PS1".into(), "$ ".into());
    let cluster = cluster_terminals_of("terminal-five", "/bin/sh", base, &["a", "b"]).await;
    let core = &cluster.core;
    let (first, second) = (core.cluster(0), core.cluster(1));
    let views = [
        (core.frame(0), first.clone(), vec!["a1", "a2"]),
        (core.frame(1), second.clone(), vec!["b1"]),
        (MAIN.to_string(), String::new(), vec!["s1", "s2"]),
    ];
    let mut pollers: Vec<Poller> = views
        .iter()
        .enumerate()
        .map(|(index, (origin, _, _))| Poller::new(origin, &format!("session-{index}")))
        .collect();
    let mut pids = HashMap::new();
    for ((origin, id, tabs), poller) in views.iter().zip(pollers.iter_mut()) {
        poller.open(core).await;
        let mut seen = Vec::new();
        for tab in tabs {
            if id.is_empty() {
                open_standalone(core, tab).await.unwrap();
            } else {
                open_cluster_terminal(core, origin, id, tab).await;
            }
            seen.extend(until_output(core, poller, tab).await);
            stdin(
                core,
                origin,
                tab,
                &format!("printf 'M%sM P%sQ\\n' {tab} $$\r"),
            )
            .await;
            let printed = poller.until(core, tab, "Q\r\n").await;
            let text = output(&printed, tab);
            assert!(text.contains(&format!("M{tab}M")), "{text:?}");
            pids.insert(tab.to_string(), printed_pid(&text));
            seen.extend(printed);
        }
        // Each view got its own terminals' messages and no other's.
        let own: std::collections::BTreeSet<String> =
            tabs.iter().map(|tab| tab.to_string()).collect();
        assert_eq!(ids_of(&seen), own);
    }
    assert_eq!(core.terminals.pids().len(), 5);

    // Closing one ends its shell alone.
    send(core, &core.frame(0), "terminal:close", json!({"id": "a1"})).await;
    until_dead(&[pids["a1"]], Duration::from_secs(2)).await;
    for tab in ["a2", "b1", "s1", "s2"] {
        assert!(alive(pids[tab]), "{tab}");
    }

    // The main window restarts its queue, as a reload does: its terminals keep
    // running, and one resumes with a new token.
    let mut reloaded = Poller::new(MAIN, "reloaded");
    reloaded.open(core).await;
    for tab in ["s1", "s2"] {
        assert!(alive(pids[tab]), "{tab}");
    }
    open_standalone(core, "s2").await.unwrap();
    // `connected`, then the last read again: the prompt after the marker.
    let seen = reloaded.until(core, "s2", "$ ").await;
    assert_eq!(seen[0]["type"], "connected");
    assert_eq!(seen[1]["type"], "stdout");
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_view_that_does_not_poll_holds_its_output_and_then_gets_all_of_it_in_order() {
    let core = terminal_core("terminal-flow", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    main.until(&core, "tab", "$ ").await;
    // About 5.6 MiB of numbered lines, then a marker the command line lacks.
    stdin(&core, MAIN, "tab", "seq 1 800000; echo fl\"\"ow-end\r").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    // What waited while nobody polled: the 1 MiB bound and one read more.
    let first = output(&main.poll(&core, Duration::from_millis(500)).await, "tab");
    assert!(
        first.len() <= (1 << 20) + 2 * 64 * 1024,
        "{} bytes waited",
        first.len()
    );
    let mut text = first;
    let started = Instant::now();
    while !text.contains("flow-end") {
        assert!(started.elapsed() < Duration::from_secs(60));
        text.push_str(&output(
            &main.poll(&core, Duration::from_millis(500)).await,
            "tab",
        ));
    }
    let numbers: Vec<u32> = text
        .split("\r\n")
        .filter_map(|line| line.parse().ok())
        .collect();
    assert_eq!(numbers.len(), 800_000);
    assert!(
        numbers
            .iter()
            .enumerate()
            .all(|(index, number)| *number == index as u32 + 1)
    );
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_queue_closed_for_60_s_gets_connected_and_the_last_output_of_each_terminal() {
    let core = terminal_core("terminal-reopen", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    for tab in ["one", "two"] {
        open_standalone(&core, tab).await.unwrap();
        main.until(&core, tab, "$ ").await;
        stdin(&core, MAIN, tab, &format!("echo last-of-{tab}\r")).await;
        main.until(&core, tab, &format!("last-of-{tab}\r\n")).await;
    }
    // No poll for 60 s closes the queue; the next poll of the same session
    // opens it again. The clock pauses only now, after the catalog's scan.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    let mut seen = Vec::new();
    let started = Instant::now();
    let own = |seen: &[Value], tab: &str| -> Vec<Value> {
        seen.iter()
            .filter(|message| message["id"] == tab)
            .cloned()
            .collect()
    };
    while ["one", "two"].iter().any(|tab| own(&seen, tab).len() < 2) {
        assert!(started.elapsed() < Duration::from_secs(10), "{seen:?}");
        seen.extend(main.poll(&core, Duration::from_millis(500)).await);
    }
    // Each terminal's `connected`, then its last read again: the prompt
    // after its last line.
    for tab in ["one", "two"] {
        let own = own(&seen, tab);
        assert_eq!(own[0]["type"], "connected", "{own:?}");
        assert_eq!(own[1]["type"], "stdout", "{own:?}");
        assert!(own[1]["text"].as_str().unwrap().ends_with("$ "), "{own:?}");
    }
    let lines = core.lines.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("closed the queue of main")),
        "{lines:?}"
    );
    core.terminals.stop_all();
}

#[tokio::test]
async fn stop_all_leaves_no_shell_running() {
    let core = terminal_core("terminal-stop-all", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    let mut pids = Vec::new();
    for tab in ["one", "two", "three"] {
        open_standalone(&core, tab).await.unwrap();
        main.until(&core, tab, "$ ").await;
        // The pid stays the same through `exec`, and the quit's signals may
        // reach the shell just before it, which an interactive shell outlives
        // (research R12).
        stdin(&core, MAIN, tab, "printf 'P%sQ\\n' $$; exec sleep 300\r").await;
        pids.push(printed_pid(&output(
            &main.until(&core, tab, "Q\r\n").await,
            tab,
        )));
    }
    core.terminals.stop_all();
    until_dead(&pids, Duration::from_secs(2)).await;
}

#[tokio::test]
async fn stop_all_kills_what_ignores_its_signals() {
    let core = terminal_core("terminal-stop-all-ignored", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    main.until(&core, "tab", "$ ").await;
    // Ignored signals stay ignored across `exec`.
    stdin(
        &core,
        MAIN,
        "tab",
        "trap '' TERM HUP; printf 'P%sQ\\n' $$; exec sleep 300\r",
    )
    .await;
    let pid = printed_pid(&output(&main.until(&core, "tab", "Q\r\n").await, "tab"));
    core.terminals.stop_all();
    until_dead(&[pid], Duration::from_secs(2)).await;
}

#[tokio::test]
async fn a_close_leaves_nothing_of_its_terminal_running() {
    let core = terminal_core("terminal-close-ends-all", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    let mut pids = Vec::new();
    // A close right after the pid, as the hangup may reach the shell just
    // before its `exec`, and one that ignores the hangup (research R12).
    for (tab, ignore) in [("racing", ""), ("ignoring", "trap '' HUP; ")] {
        open_standalone(&core, tab).await.unwrap();
        main.until(&core, tab, "$ ").await;
        stdin(
            &core,
            MAIN,
            tab,
            &format!("{ignore}printf 'P%sQ\\n' $$; exec sleep 300\r"),
        )
        .await;
        pids.push(printed_pid(&output(
            &main.until(&core, tab, "Q\r\n").await,
            tab,
        )));
        send(&core, MAIN, "terminal:close", json!({"id": tab})).await;
    }
    until_dead(&pids, Duration::from_secs(3)).await;
}

// Node terminals (User Story 4; contracts/node-shell.md)
//
// pc/main/shell-session/node-shell-session/technical.test.ts (research R17).

const PODS: &str = "/api/v1/namespaces/kube-system/pods";

/// A connected cluster whose node `n1` runs `os`, with a kubectl that records
/// its arguments and, for `attach`, prints a prompt and stays until its pty
/// closes; and the watch of the pods, to send their phases into.
async fn node_cluster(
    name: &str,
    os: &str,
    os_image: &str,
) -> (ClusterTerminals, fake_api::Stream) {
    let dir = temp_dir(&format!("{name}-home"));
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let cluster = cluster_terminals(name, "/bin/sh", cluster_base(&home, None)).await;
    let bin = cluster.core.dir.join("bin");
    fs::rename(bin.join("kubectl"), bin.join("kubectl-recorded")).unwrap();
    // By its full path: the core runs a copy of the bundled kubectl too.
    fs::write(
        bin.join("kubectl"),
        format!(
            "#!/bin/sh\n'{}' \"$@\"\ncase \" $* \" in *\" attach \"*) printf 'node-prompt$ '; exec cat ;; esac\n",
            bin.join("kubectl-recorded").display()
        ),
    )
    .unwrap();
    fs::set_permissions(
        bin.join("kubectl"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    cluster.api.set(
        "GET",
        "/api/v1/nodes/n1",
        fake_api::Answer::json(
            200,
            json!({"metadata": {"name": "n1"}, "status": {"nodeInfo": {"operatingSystem": os, "osImage": os_image}}}),
        ),
    );
    cluster.api.set(
        "POST",
        PODS,
        fake_api::Answer::json(201, json!({"kind": "Pod"})),
    );
    let watch = cluster.api.stream(PODS);
    (cluster, watch)
}

async fn open_node_terminal(cluster: &ClusterTerminals, id: &str) {
    let core = &cluster.core;
    let frame = cluster.frame();
    let token = request(core, &frame, "cluster:shell-api", json!([cluster.id(), id]))
        .await
        .unwrap();
    request(
        core,
        &frame,
        "terminal:open",
        json!({"id": id, "type": "node", "node": "n1", "shellToken": token}),
    )
    .await
    .unwrap();
}

/// The pod the core asked for, once it did.
async fn created_pod(cluster: &ClusterTerminals) -> Value {
    let started = Instant::now();
    loop {
        if let Some(created) = cluster
            .api
            .requests_of(PODS)
            .into_iter()
            .find(|request| request.method == "POST")
        {
            return serde_json::from_slice(&created.body).unwrap();
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "no pod created"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Sends the pod's phase on the watch, once the watch is open.
async fn pod_phase(watch: &fake_api::Stream, pod: &str, status: Value) {
    watch.wait_opened(1).await;
    watch.send(format!(
        "{}\n",
        json!({"type": "MODIFIED", "object": {"metadata": {"name": pod}, "status": status}})
    ));
}

/// Whether the core asked to delete `pod`, waiting at most `within`.
async fn deleted(cluster: &ClusterTerminals, pod: &str, within: Duration) -> bool {
    let path = format!("{PODS}/{pod}");
    let started = Instant::now();
    while started.elapsed() < within {
        if cluster
            .api
            .requests_of(&path)
            .iter()
            .any(|request| request.method == "DELETE")
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

/// The messages of terminal `id` until `done` holds for them.
async fn until_messages(
    core: &TerminalCore,
    poller: &mut Poller,
    id: &str,
    done: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let started = Instant::now();
    let mut seen = Vec::new();
    while !done(&seen) {
        assert!(started.elapsed() < Duration::from_secs(20), "{seen:?}");
        seen.extend(
            poller
                .poll(core, Duration::from_millis(300))
                .await
                .into_iter()
                .filter(|message| message["id"] == id),
        );
    }
    seen
}

#[tokio::test]
async fn a_node_terminal_attaches_to_its_pod_and_deletes_it_when_it_ends() {
    let (cluster, watch) = node_cluster("terminal-node", "linux", "Ubuntu 24.04").await;
    cluster.set_cluster_preferences(json!({
        "nodeShellImage": "registry.local/shell:1",
        "imagePullSecret": "pull-secret",
    }));
    let core = &cluster.core;
    let mut poller = Poller::new(&cluster.frame(), "frame");
    poller.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let pod = created_pod(&cluster).await;
    let name = pod["metadata"]["name"].as_str().unwrap().to_string();
    assert!(name.starts_with("node-shell-"), "{name}");
    assert_eq!(pod["metadata"]["namespace"], "kube-system");
    assert_eq!(pod["spec"]["nodeName"], "n1");
    assert_eq!(
        pod["spec"]["containers"][0]["image"],
        "registry.local/shell:1"
    );
    assert_eq!(
        pod["spec"]["imagePullSecrets"],
        json!([{"name": "pull-secret"}])
    );
    pod_phase(&watch, &name, json!({"phase": "Pending"})).await;
    pod_phase(&watch, &name, json!({"phase": "Running"})).await;
    let seen = poller.until(core, "node", "node-prompt$ ").await;
    assert_eq!(
        statuses(&seen, "info"),
        [
            "Starting cluster proxy ...",
            "Checking kubectl v1.37.2 ...",
            "Creating node shell pod ...",
            "Waiting for the node shell pod ...",
            "Resolving shell environment ...",
            "Starting shell ...",
        ]
    );
    let access = cluster.tools.proxies().paths(&cluster.id());
    let attach = fake_api::kubectl_commands(&core.dir.join("bin"), "kubectl")
        .into_iter()
        .find(|call| call.args.iter().any(|arg| arg == "attach"))
        .unwrap();
    assert_eq!(
        attach.args,
        [
            "--cache-dir".to_string(),
            access.cache.display().to_string(),
            "attach".into(),
            "-q".into(),
            "-i".into(),
            "-t".into(),
            "-n".into(),
            "kube-system".into(),
            name.clone(),
        ]
    );
    // The environment of a cluster terminal (contracts/node-shell.md).
    assert_eq!(
        attach.kubecachedir,
        Some(access.cache.display().to_string())
    );
    assert!(attach.token_sha256.is_some());
    // A reload keeps the pod and the attach.
    let mut reloaded = Poller::new(&cluster.frame(), "reloaded");
    reloaded.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let seen = reloaded.until(core, "node", "node-prompt$ ").await;
    assert_eq!(seen[0]["type"], "connected");
    assert!(!deleted(&cluster, &name, Duration::from_millis(300)).await);
    assert_eq!(
        cluster
            .api
            .requests_of(PODS)
            .iter()
            .filter(|request| request.method == "POST")
            .count(),
        1
    );
    // The close deletes it.
    send(
        core,
        &cluster.frame(),
        "terminal:close",
        json!({"id": "node"}),
    )
    .await;
    assert!(deleted(&cluster, &name, Duration::from_secs(5)).await);
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_failed_node_pod_gives_its_reason_and_is_deleted() {
    let (cluster, watch) = node_cluster("terminal-node-failed", "linux", "").await;
    let core = &cluster.core;
    let mut poller = Poller::new(&cluster.frame(), "frame");
    poller.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let name = created_pod(&cluster).await["metadata"]["name"]
        .as_str()
        .unwrap()
        .to_string();
    pod_phase(
        &watch,
        &name,
        json!({"phase": "Failed", "containerStatuses": [
            {"state": {"terminated": {"reason": "Error", "exitCode": 127}}}
        ]}),
    )
    .await;
    let seen = until_messages(core, &mut poller, "node", |seen| {
        statuses(seen, "error").len() >= 2
    })
    .await;
    assert_eq!(
        statuses(&seen, "error"),
        [
            "Error occurred: Failed to be created: Error (exit code 127)",
            "Failed to open the shell session: failed to create node pod",
        ]
    );
    assert!(deleted(&cluster, &name, Duration::from_secs(5)).await);
    assert!(core.terminals.pids().is_empty());
}

#[tokio::test]
async fn a_node_pod_that_does_not_run_in_2_minutes_times_out_and_is_deleted() {
    let (cluster, watch) = node_cluster("terminal-node-timeout", "linux", "").await;
    let core = &cluster.core;
    let mut poller = Poller::new(&cluster.frame(), "frame");
    poller.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let name = created_pod(&cluster).await["metadata"]["name"]
        .as_str()
        .unwrap()
        .to_string();
    watch.wait_opened(1).await;
    // The clock pauses only now, after the cluster's connection.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(121)).await;
    tokio::time::resume();
    let seen = until_messages(core, &mut poller, "node", |seen| {
        !statuses(seen, "error").is_empty()
    })
    .await;
    assert_eq!(
        statuses(&seen, "error")[0],
        "Error occurred: Pod creation timed out"
    );
    assert!(deleted(&cluster, &name, Duration::from_secs(5)).await);
}

#[tokio::test]
async fn a_node_terminal_closed_while_its_pod_starts_deletes_the_pod_and_reports_nothing() {
    let (cluster, watch) = node_cluster("terminal-node-early-close", "linux", "").await;
    let core = &cluster.core;
    let mut poller = Poller::new(&cluster.frame(), "frame");
    poller.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let name = created_pod(&cluster).await["metadata"]["name"]
        .as_str()
        .unwrap()
        .to_string();
    watch.wait_opened(1).await;
    send(
        core,
        &cluster.frame(),
        "terminal:close",
        json!({"id": "node"}),
    )
    .await;
    assert!(deleted(&cluster, &name, Duration::from_secs(5)).await);
    let seen = poller.poll(core, Duration::from_millis(500)).await;
    assert!(statuses(&seen, "error").is_empty(), "{seen:?}");
}

#[tokio::test]
async fn a_node_terminal_s_pod_is_deleted_when_its_cluster_disconnects() {
    let (cluster, watch) = node_cluster("terminal-node-disconnect", "linux", "").await;
    let core = &cluster.core;
    let mut poller = Poller::new(&cluster.frame(), "frame");
    poller.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let name = created_pod(&cluster).await["metadata"]["name"]
        .as_str()
        .unwrap()
        .to_string();
    pod_phase(&watch, &name, json!({"phase": "Running"})).await;
    poller.until(core, "node", "node-prompt$ ").await;
    core.clusters.deactivate(&cluster.id(), &cluster.frames);
    assert!(deleted(&cluster, &name, Duration::from_secs(5)).await);
    assert!(core.terminals.pids().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_all_deletes_every_node_terminal_s_pod() {
    let (cluster, watch) = node_cluster("terminal-node-quit", "linux", "").await;
    let core = &cluster.core;
    let mut poller = Poller::new(&cluster.frame(), "frame");
    poller.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let name = created_pod(&cluster).await["metadata"]["name"]
        .as_str()
        .unwrap()
        .to_string();
    pod_phase(&watch, &name, json!({"phase": "Running"})).await;
    poller.until(core, "node", "node-prompt$ ").await;
    core.terminals.stop_all();
    // `stop_all` waited for the deletion.
    assert!(deleted(&cluster, &name, Duration::from_millis(1)).await);
}

#[tokio::test]
async fn a_node_pod_the_api_server_refuses_gives_its_message_and_is_deleted() {
    let (cluster, _watch) = node_cluster("terminal-node-refused", "linux", "").await;
    cluster.api.set(
        "POST",
        PODS,
        fake_api::Answer::status(403, "Forbidden", "pods is forbidden: no access"),
    );
    let core = &cluster.core;
    let mut poller = Poller::new(&cluster.frame(), "frame");
    poller.open(core).await;
    open_node_terminal(&cluster, "node").await;
    let name = created_pod(&cluster).await["metadata"]["name"]
        .as_str()
        .unwrap()
        .to_string();
    let seen = until_messages(core, &mut poller, "node", |seen| {
        statuses(seen, "error").len() >= 2
    })
    .await;
    assert_eq!(
        statuses(&seen, "error")[0],
        "Error occurred: pods is forbidden: no access"
    );
    // A creation that failed may still have left a pod: it is deleted too.
    assert!(deleted(&cluster, &name, Duration::from_secs(5)).await);
}

// The clipboard fallback (contracts/channels.md; research R14)

#[tokio::test]
async fn the_clipboard_is_answered_only_for_a_view_with_a_running_terminal() {
    let core = terminal_core("terminal-clipboard-refused", "/bin/sh").await;
    for origin in [MAIN.to_string(), core.frame(0)] {
        for (channel, payload) in [
            ("terminal:clipboard-write", json!("text")),
            ("terminal:clipboard-read", Value::Null),
        ] {
            assert_eq!(
                request(&core, &origin, channel, payload).await.unwrap_err(),
                format!("{channel} is answered only for a view with a running terminal"),
                "{origin} {channel}"
            );
        }
    }
}

/// Writes and reads the real pasteboard, restoring its text afterwards; run
/// with `--ignored`.
#[tokio::test]
#[ignore = "writes the user's pasteboard"]
async fn the_clipboard_takes_and_gives_back_a_thousand_lines_unchanged() {
    let core = terminal_core("terminal-clipboard", "/bin/sh").await;
    let mut main = Poller::new(MAIN, "main");
    main.open(&core).await;
    open_standalone(&core, "tab").await.unwrap();
    main.until(&core, "tab", "$ ").await;
    let saved = std::process::Command::new("/usr/bin/pbpaste")
        .output()
        .unwrap()
        .stdout;
    let text: String = (1..=1000)
        .map(|line| format!("line {line}\twith é and 😀 \\ \"quotes\"\n"))
        .collect();
    let written = request(&core, MAIN, "terminal:clipboard-write", json!(text)).await;
    let read = request(&core, MAIN, "terminal:clipboard-read", Value::Null).await;
    let mut restore = std::process::Command::new("/usr/bin/pbcopy")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(restore.stdin.as_mut().unwrap(), &saved).unwrap();
    drop(restore.stdin.take());
    restore.wait().unwrap();
    assert_eq!(written, Ok(Value::Null));
    assert_eq!(read, Ok(json!(text)));
    core.terminals.stop_all();
}

#[tokio::test]
async fn a_cluster_terminal_closed_while_it_starts_starts_no_shell_and_reports_nothing() {
    let dir = temp_dir("terminal-cluster-early-close-home");
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let cluster = cluster_terminals(
        "terminal-cluster-early-close",
        "/bin/sh",
        cluster_base(&home, None),
    )
    .await;
    let core = &cluster.core;
    let frame = cluster.frame();
    let mut poller = Poller::new(&frame, "frame");
    poller.open(core).await;
    // The close follows the open at once, while the proxy, kubectl and the
    // environment are prepared.
    open_cluster_terminal(core, &frame, &cluster.id(), "early").await;
    send(core, &frame, "terminal:close", json!({"id": "early"})).await;
    let seen = poller.poll(core, Duration::from_secs(2)).await;
    assert!(statuses(&seen, "error").is_empty(), "{seen:?}");
    assert!(output(&seen, "early").is_empty(), "{seen:?}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(core.terminals.pids().is_empty());
}
