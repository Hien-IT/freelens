/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The port forwards of `specs/012-main-port-forward`: the routes
//! (contracts/routes.md) and the channel (contracts/wait-until-port-free.md)
//! through a core of one or two clusters at the fake API server, with a fake
//! kubectl that listens with `nc` (research R9); and, run by hand, the
//! bundled kubectl through the access on the kind cluster.

mod fake_api;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fake_api::{
    Context, FakeApi, Tls, User, free_port, kubectl_calls, port_forward_pids,
    set_port_forward_mode, set_port_forward_port, temp_dir, write_fake_port_forward_kubectl,
    write_kubeconfig,
};
use freelens_tauri::catalog::{Catalog, CatalogLog};
use freelens_tauri::cluster::Clusters;
use freelens_tauri::foundation::download::Trust;
use freelens_tauri::foundation::paths::BuildKind;
use freelens_tauri::foundation::shell_env::{Env, ShellEnv};
use freelens_tauri::frames::{self, Frames};
use freelens_tauri::kube_tools::access::Limits;
use freelens_tauri::kube_tools::kubectl::Versions;
use freelens_tauri::kube_tools::{self, KubeTools, Paths};
use freelens_tauri::messaging::{Channels, Log, Messaging, routes};
use freelens_tauri::port_forward::{PortForwards, Timing};
use freelens_tauri::routes::{Env as RouteEnv, Routes};
use freelens_tauri::scheme::{Asset, State};
use freelens_tauri::stores::{Machine, Stores};
use http::{Method, Request, Response, StatusCode, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MAIN: &str = "freelens-app://renderer.freelens.app";
const KUBECTL: &str = "kubectl";
const BUNDLED_KUBECTL: &str = "../../freelens/binaries/client/darwin/arm64/kubectl";

fn logger() -> (Log, Arc<Mutex<Vec<String>>>) {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = Arc::clone(&lines);
    (
        Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_string())),
        lines,
    )
}

fn shell() -> Env {
    [("PATH", "/usr/bin:/bin"), ("FREELENS_TEST_MARK", "shell")]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn short() -> Timing {
    Timing {
        report: Duration::from_secs(3),
        listen: Duration::from_secs(2),
        retry: Duration::from_millis(50),
    }
}

/// Where the clusters of a core are.
enum Source {
    /// The fake API server, with this many contexts.
    Fake(usize),
    /// The kind cluster of this kubeconfig, with the bundled kubectl.
    Kind(PathBuf),
}

struct Core {
    api: Option<FakeApi>,
    dir: PathBuf,
    data_dir: PathBuf,
    bin: PathBuf,
    catalog: Catalog,
    clusters: Clusters,
    frames: Frames,
    messaging: Messaging,
    routes: Routes,
    state: State,
    tools: KubeTools,
    forwards: PortForwards,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Drop for Core {
    fn drop(&mut self) {
        self.forwards.stop_all();
    }
}

impl Core {
    fn id(&self) -> String {
        self.catalog.cluster_ids()[0].clone()
    }

    fn frame_of(id: &str) -> String {
        format!("freelens-app://{id}.renderer.freelens.app")
    }

    fn frame(&self) -> String {
        Self::frame_of(&self.id())
    }

    fn log_text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }

    fn calls(&self) -> usize {
        kubectl_calls(&self.bin, KUBECTL).len()
    }

    fn pids(&self) -> Vec<i32> {
        port_forward_pids(&self.bin, KUBECTL)
    }

    fn mode(&self, mode: &str) {
        set_port_forward_mode(&self.bin, KUBECTL, mode);
    }
}

/// A core of the clusters of `source`, each connected, with the fake
/// kubectl, or the bundled one for kind, as the bundled kubectl.
async fn core_with(source: Source, timing: Timing) -> Core {
    let dir = temp_dir("port-forward");
    let file = dir.join("kubeconfig");
    let api = match &source {
        Source::Fake(contexts) => {
            let api = FakeApi::start(Tls::None, &dir).await;
            let contexts: Vec<Context> = ["a", "b", "c"][..*contexts]
                .iter()
                .map(|name| Context::new(name, &api, User::Token(fake_api::TOKEN.into())))
                .collect();
            write_kubeconfig(&file, Some(&api), &contexts);
            Some(api)
        }
        Source::Kind(kubeconfig) => {
            std::fs::copy(kubeconfig, &file).unwrap();
            None
        }
    };
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(
        data_dir.join("lens-user-store.json"),
        json!({"preferences": {"syncKubeconfigEntries": [{"filePath": file}]}}).to_string(),
    )
    .unwrap();
    let (log, lines) = logger();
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
    clusters.set_shell(ShellEnv::ready(shell()));
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    match &source {
        Source::Fake(_) => {
            write_fake_port_forward_kubectl(&bin, KUBECTL);
            // The port it picks when it is asked for any; a test that starts
            // two such forwards sets its own.
            set_port_forward_port(&bin, KUBECTL, free_port());
        }
        Source::Kind(_) => {
            std::fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR")).join(BUNDLED_KUBECTL),
                bin.join(KUBECTL),
            )
            .unwrap();
        }
    }
    let temp = dir.join("tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let tools = KubeTools::with(
        &clusters,
        &catalog,
        &stores,
        Arc::clone(&log),
        Paths {
            bundled: bin.clone(),
            temp,
        },
        Versions::embedded(),
        Trust::Platform,
        Limits::default(),
    );
    kube_tools::register_channels(&mut channels, &tools).unwrap();
    let forwards = PortForwards::with_timing(&clusters, &tools, Arc::clone(&log), timing);
    forwards.register(&mut channels).unwrap();
    let mut routes = Routes::default();
    forwards.register_routes(&mut routes).unwrap();
    let state = State {
        catalog: catalog.clone(),
        open_cluster: None,
        log: Box::new(|_| {}),
    };
    catalog.start();
    tokio::time::timeout(Duration::from_secs(10), catalog.scanned())
        .await
        .unwrap();
    if let Some(api) = &api {
        api.serve_a_cluster();
    }
    for id in catalog.cluster_ids() {
        clusters.connection(&id).unwrap().activate(false).await;
        assert!(!clusters.state(&id).unwrap().disconnected, "{id} connects");
    }
    Core {
        api,
        dir,
        data_dir,
        bin,
        catalog,
        clusters,
        frames,
        messaging: channels.build(),
        routes,
        state,
        tools,
        forwards,
        lines,
    }
}

async fn core() -> Core {
    core_with(Source::Fake(1), short()).await
}

fn no_assets(_: &str) -> Option<Asset> {
    None
}

async fn route(core: &Core, host: &str, method: Method, target: &str) -> Response<Vec<u8>> {
    let request = Request::builder()
        .method(method)
        .uri(format!("{host}/api/pods/port-forward/{target}"))
        .body(Vec::new())
        .unwrap();
    core.routes
        .handle(
            request,
            RouteEnv {
                state: &core.state,
                assets: &no_assets,
            },
        )
        .await
}

fn body(response: &Response<Vec<u8>>) -> Value {
    serde_json::from_slice(response.body()).unwrap_or(Value::Null)
}

/// A start from the core's frame: the status and the body.
async fn start(core: &Core, target: &str) -> (StatusCode, Value) {
    let response = route(core, &core.frame(), Method::POST, target).await;
    (response.status(), body(&response))
}

async fn get(core: &Core, target: &str) -> Value {
    body(&route(core, &core.frame(), Method::GET, target).await)
}

async fn stop(core: &Core, target: &str) -> (StatusCode, Value) {
    let response = route(core, &core.frame(), Method::DELETE, target).await;
    (response.status(), body(&response))
}

async fn channel(core: &Core, host: &str, payload: Value) -> Result<Value, String> {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("{host}/ipc/request"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(
            json!({"channel": "wait-until-port-free", "payload": payload})
                .to_string()
                .into_bytes(),
        )
        .unwrap();
    let response = routes::handle(request, &core.catalog, &core.messaging).await;
    let body: Value = serde_json::from_slice(response.body()).unwrap_or(Value::Null);
    if response.status() == StatusCode::OK {
        Ok(body["payload"].clone())
    } else {
        Err(body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_string())
    }
}

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Whether a connection to the local port is refused.
fn refused(port: u16) -> bool {
    std::net::TcpStream::connect(("127.0.0.1", port))
        .is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionRefused)
}

async fn until(what: &str, limit: Duration, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < limit, "{what} within {limit:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// ---------------------------------------------------------------------------
// Starting a forward (User Story 1)

#[tokio::test]
async fn runs_kubectl_with_the_proxy_kubeconfig_and_its_cache_directory() {
    let core = core().await;
    let local = free_port();
    set_port_forward_port(&core.bin, KUBECTL, local);
    let response = route(
        &core,
        &core.frame(),
        Method::POST,
        "some-namespace/pod/some-pod?port=80&forwardPort=0&address=localhost",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(body(&response), json!({"port": local}));
    let access = core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    let calls = kubectl_calls(&core.bin, KUBECTL);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].args,
        [
            "--kubeconfig",
            &access.kubeconfig.to_string_lossy(),
            "--cache-dir",
            &access.cache.to_string_lossy(),
            "port-forward",
            "--address",
            "localhost",
            "-n",
            "some-namespace",
            "pod/some-pod",
            "0:80",
        ]
    );
    assert_eq!(
        calls[0].kubecachedir.as_deref(),
        Some(&*access.cache.to_string_lossy())
    );
    assert_eq!(
        calls[0].token_sha256.as_deref(),
        Some(sha256(core.tools.access().secret()).as_str())
    );
    assert_eq!(calls[0].mark, "shell");
    assert!(!refused(local));
}

#[tokio::test]
async fn a_chosen_local_port_and_the_address_are_passed_as_given() {
    let core = core().await;
    let local = free_port();
    assert_eq!(
        start(
            &core,
            &format!("ns/service/web?port=80&forwardPort={local}")
        )
        .await,
        (StatusCode::OK, json!({"port": local}))
    );
    let other = free_port();
    set_port_forward_port(&core.bin, KUBECTL, other);
    assert_eq!(
        start(
            &core,
            "ns/pod/web?port=8080&forwardPort=0&address=127.0.0.1,%20::1"
        )
        .await,
        (StatusCode::OK, json!({"port": other}))
    );
    let calls = kubectl_calls(&core.bin, KUBECTL);
    assert_eq!(
        calls[0].args[5..],
        [
            "--address",
            "localhost",
            "-n",
            "ns",
            "service/web",
            &format!("{local}:80")
        ]
    );
    assert_eq!(
        calls[1].args[5..],
        [
            "--address",
            "127.0.0.1,::1",
            "-n",
            "ns",
            "pod/web",
            "0:8080"
        ]
    );
}

#[tokio::test]
async fn a_running_forward_is_answered_again_whatever_the_request_asks() {
    let core = core().await;
    let local = free_port();
    set_port_forward_port(&core.bin, KUBECTL, local);
    assert_eq!(
        start(&core, "ns/pod/web?port=80&forwardPort=0").await.1,
        json!({"port": local})
    );
    let again = start(
        &core,
        &format!(
            "ns/pod/web?port=80&forwardPort={}&address=0.0.0.0",
            free_port()
        ),
    )
    .await;
    assert_eq!(again, (StatusCode::OK, json!({"port": local})));
    assert_eq!(core.calls(), 1);
}

#[tokio::test]
async fn concurrent_starts_of_one_key_run_one_kubectl() {
    let core = core().await;
    core.mode("late");
    let local = free_port();
    set_port_forward_port(&core.bin, KUBECTL, local);
    let starts = (0..10).map(|_| start(&core, "ns/pod/web?port=80&forwardPort=0"));
    let answers = futures::future::join_all(starts).await;
    assert!(
        answers
            .iter()
            .all(|answer| *answer == (StatusCode::OK, json!({"port": local}))),
        "{answers:?}"
    );
    assert_eq!(core.calls(), 1);
}

#[tokio::test]
async fn kills_kubectl_and_lists_nothing_when_kubectl_never_says_which_port_it_forwards() {
    let core = core_with(
        Source::Fake(1),
        Timing {
            report: Duration::from_millis(600),
            ..short()
        },
    )
    .await;
    core.mode("silent");
    assert_eq!(
        start(&core, "some-namespace/pod/some-pod?port=80&forwardPort=0").await,
        (
            StatusCode::BAD_REQUEST,
            json!({"message": "Failed to forward port 80 to random port"})
        )
    );
    assert!(!alive(core.pids()[0]));
    assert!(core.forwards.pids().is_empty());
    let local = free_port();
    assert_eq!(
        start(
            &core,
            &format!("some-namespace/pod/some-pod?port=80&forwardPort={local}")
        )
        .await,
        (
            StatusCode::BAD_REQUEST,
            json!({"message": format!("Failed to forward port 80 to {local}")})
        )
    );
    core.mode("listen");
    assert_eq!(
        start(
            &core,
            &format!("some-namespace/pod/some-pod?port=80&forwardPort={local}")
        )
        .await,
        (StatusCode::OK, json!({"port": local}))
    );
    assert_eq!(core.calls(), 3);
    let log = core.log_text();
    assert!(
        log.contains("Creating a new port-forward some-namespace/pod/some-pod:80"),
        "{log}"
    );
    assert!(
        log.contains(
            "[PORT-FORWARD-ROUTE]: failed to start a port-forward {\"namespace\":\"some-namespace\",\"port\":80,\"resourceType\":\"pod\",\"resourceName\":\"some-pod\"}"
        ),
        "{log}"
    );
    assert!(!log.contains(core.tools.access().secret()));
}

#[tokio::test]
async fn a_kubectl_that_ends_or_fails_fails_the_start_at_once() {
    let core = core().await;
    for mode in ["exit", "fail"] {
        core.mode(mode);
        let started = Instant::now();
        assert_eq!(
            start(&core, &format!("ns/pod/{mode}?port=80")).await,
            (
                StatusCode::BAD_REQUEST,
                json!({"message": "Failed to forward port 80 to random port"})
            ),
            "{mode}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{mode}");
    }
    assert!(core.forwards.pids().is_empty());
}

#[tokio::test]
async fn values_kubectl_must_not_get_are_refused_before_it_runs() {
    let core = core().await;
    let failure = |message: &str| (StatusCode::BAD_REQUEST, json!({"message": message}));
    assert_eq!(
        start(&core, "ns/pod/web?port=abc").await,
        failure("Failed to forward port NaN")
    );
    assert_eq!(
        start(&core, "ns/pod/web?port=0").await,
        failure("Failed to forward port 0")
    );
    assert_eq!(
        start(&core, "ns/pod/web?port=65536").await,
        failure("Failed to forward port 65536")
    );
    assert_eq!(
        start(&core, "ns/pod/web?forwardPort=8080").await,
        failure("Failed to forward port 0")
    );
    assert_eq!(
        start(&core, "ns/pod/?port=80").await,
        failure("Failed to forward port 80")
    );
    assert_eq!(
        start(&core, "ns/pod/-x?port=80").await,
        failure("Failed to forward port 80")
    );
    assert_eq!(
        start(&core, "--kubeconfig=x/pod/web?port=80").await,
        failure("Failed to forward port 80")
    );
    assert_eq!(
        start(&core, "ns/-x/web?port=80").await,
        failure("Failed to forward port 80")
    );
    assert_eq!(core.calls(), 0);
    let log = core.log_text();
    assert!(
        log.contains("[PORT-FORWARD-ROUTE]: failed to open a port-forward: \"NaN\" is not a port"),
        "{log}"
    );
}

#[tokio::test]
async fn other_paths_and_the_main_window_find_no_route() {
    let core = core().await;
    for target in [
        "ns/pod?port=80",
        "ns/pod/web/x?port=80",
        "ns/pod/%FF?port=80",
    ] {
        let response = route(&core, &core.frame(), Method::POST, target).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{target}");
    }
    for method in [Method::GET, Method::POST, Method::DELETE] {
        let response = route(&core, MAIN, method, "ns/pod/web?port=80").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    assert_eq!(core.calls(), 0);
}

#[tokio::test]
async fn a_percent_encoded_name_reaches_kubectl_decoded() {
    let core = core().await;
    assert_eq!(
        start(&core, "n%73/pod/w%65b?port=80").await.0,
        StatusCode::OK
    );
    assert_eq!(
        kubectl_calls(&core.bin, KUBECTL)[0].args[8..10],
        ["ns", "pod/web"]
    );
}

// ---------------------------------------------------------------------------
// Stopping a forward, the free port, the end of forwards (User Story 2)

#[tokio::test]
async fn a_stopped_forward_ends_and_frees_its_port() {
    let core = core().await;
    let local = free_port();
    let target = format!("ns/pod/web?port=80&forwardPort={local}");
    assert_eq!(start(&core, &target).await.0, StatusCode::OK);
    let pid = core.pids()[0];
    assert_eq!(
        stop(&core, &target).await,
        (StatusCode::OK, json!({"status": true}))
    );
    until("kubectl ends", Duration::from_secs(1), || !alive(pid)).await;
    assert_eq!(
        channel(&core, &core.frame(), json!({"port": local})).await,
        Ok(Value::Null)
    );
    assert_eq!(
        start(&core, &target).await,
        (StatusCode::OK, json!({"port": local}))
    );
    assert_eq!(core.calls(), 2);
}

#[tokio::test]
async fn a_stop_without_a_forward_succeeds() {
    let core = core().await;
    assert_eq!(
        stop(&core, "ns/pod/web?port=80&forwardPort=0").await,
        (StatusCode::OK, json!({"status": true}))
    );
    assert_eq!(
        stop(&core, "ns/pod/web?port=abc").await,
        (StatusCode::OK, json!({"status": true}))
    );
}

#[tokio::test]
async fn a_stop_during_a_start_leaves_the_start_running() {
    let core = core().await;
    core.mode("late");
    let local = free_port();
    let target = format!("ns/pod/web?port=80&forwardPort={local}");
    let (started, stopped) = tokio::join!(start(&core, &target), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop(&core, &target).await
    });
    assert_eq!(stopped, (StatusCode::OK, json!({"status": true})));
    assert_eq!(started, (StatusCode::OK, json!({"port": local})));
    assert_eq!(get(&core, &target).await, json!({"port": local}));
}

#[tokio::test]
async fn a_forward_whose_kubectl_ended_is_forgotten() {
    let core = core().await;
    let target = "ns/pod/web?port=80";
    assert_eq!(start(&core, target).await.0, StatusCode::OK);
    let pid = core.pids()[0];
    unsafe { libc::kill(pid, libc::SIGKILL) };
    until("the forward is forgotten", Duration::from_secs(2), || {
        core.forwards.pids().is_empty()
    })
    .await;
    assert_eq!(start(&core, target).await.0, StatusCode::OK);
    assert_eq!(core.calls(), 2);
}

#[tokio::test]
async fn waits_in_main_for_the_port_the_renderer_names() {
    let core = core().await;
    for host in [MAIN.to_string(), core.frame()] {
        assert_eq!(
            channel(&core, &host, json!({"port": free_port()})).await,
            Ok(Value::Null)
        );
    }
}

#[tokio::test]
async fn fails_in_the_renderer_as_main_s_wait_fails() {
    let core = core().await;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_eq!(
        channel(&core, MAIN, json!({"port": port})).await,
        Err("timeout".into())
    );
}

#[tokio::test]
async fn refuses_what_is_not_a_port() {
    let core = core().await;
    for port in [json!(0), json!(65536), json!(1.5), Value::Null] {
        let started = Instant::now();
        let refused = channel(&core, MAIN, json!({"port": port})).await;
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.contains("is not a port")),
            "{port}: {refused:?}"
        );
        assert!(started.elapsed() < Duration::from_millis(100));
    }
    assert_eq!(
        channel(&core, MAIN, json!({"port": null})).await,
        Err("\"null\" is not a port".into())
    );
    assert_eq!(
        channel(&core, MAIN, json!({})).await,
        Err("\"undefined\" is not a port".into())
    );
    assert_eq!(
        channel(&core, MAIN, json!({"port": "80"})).await,
        Err("\"80\" is not a port".into())
    );
}

#[tokio::test]
async fn a_disconnect_ends_the_forwards_of_its_cluster() {
    let core = core().await;
    let local = free_port();
    assert_eq!(
        start(&core, &format!("ns/pod/web?port=80&forwardPort={local}"))
            .await
            .0,
        StatusCode::OK
    );
    let pid = core.pids()[0];
    core.clusters.disconnect(&core.id());
    until("kubectl ends", Duration::from_secs(2), || {
        !alive(pid) && refused(local)
    })
    .await;
    until("the forward is forgotten", Duration::from_secs(2), || {
        core.forwards.pids().is_empty()
    })
    .await;
}

#[tokio::test]
async fn a_cluster_leaving_the_catalog_ends_its_forwards() {
    let core = core().await;
    let local = free_port();
    assert_eq!(
        start(&core, &format!("ns/pod/web?port=80&forwardPort={local}"))
            .await
            .0,
        StatusCode::OK
    );
    let pid = core.pids()[0];
    write_kubeconfig(&core.dir.join("kubeconfig"), core.api.as_ref(), &[]);
    until("kubectl ends", Duration::from_secs(5), || {
        !alive(pid) && refused(local)
    })
    .await;
}

#[tokio::test]
async fn a_deleted_cluster_ends_its_forwards() {
    let core = core().await;
    assert_eq!(start(&core, "ns/pod/web?port=80").await.0, StatusCode::OK);
    let pid = core.pids()[0];
    core.clusters
        .delete(&core.id(), &core.frames, &core.data_dir);
    until("kubectl ends", Duration::from_secs(2), || !alive(pid)).await;
}

#[tokio::test]
async fn stop_all_ends_every_forward() {
    let core = core().await;
    let locals = [free_port(), free_port()];
    for (name, local) in ["one", "two"].into_iter().zip(locals) {
        assert_eq!(
            start(&core, &format!("ns/pod/{name}?port=80&forwardPort={local}"))
                .await
                .0,
            StatusCode::OK
        );
    }
    let pids = core.pids();
    core.forwards.stop_all();
    assert!(core.forwards.pids().is_empty());
    until("every kubectl ends", Duration::from_secs(2), || {
        pids.iter().all(|pid| !alive(*pid)) && locals.iter().all(|local| refused(*local))
    })
    .await;
}

// ---------------------------------------------------------------------------
// Getting a forward (User Story 3)

#[tokio::test]
async fn a_get_answers_the_running_forward_only() {
    let core = core().await;
    let local = free_port();
    let target = format!("ns/pod/web?port=80&forwardPort={local}");
    assert_eq!(get(&core, &target).await, json!({"port": null}));
    assert_eq!(start(&core, &target).await.0, StatusCode::OK);
    let response = route(&core, &core.frame(), Method::GET, &target).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(body(&response), json!({"port": local}));
    assert_eq!(
        get(&core, "ns/pod/web?port=80&forwardPort=0").await,
        json!({"port": local})
    );
    assert_eq!(
        get(&core, "ns/pod/web?port=abc").await,
        json!({"port": null})
    );
    let pid = core.pids()[0];
    stop(&core, &target).await;
    until("kubectl ends", Duration::from_secs(1), || !alive(pid)).await;
    until("the forward is forgotten", Duration::from_secs(1), || {
        core.forwards.pids().is_empty()
    })
    .await;
    assert_eq!(get(&core, &target).await, json!({"port": null}));
}

#[tokio::test]
async fn a_forward_that_is_starting_is_not_answered_yet() {
    let core = core().await;
    core.mode("late");
    let target = "ns/pod/web?port=80";
    let (_, during) = tokio::join!(start(&core, target), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        get(&core, target).await
    });
    assert_eq!(during, json!({"port": null}));
}

#[tokio::test]
async fn a_frame_reaches_only_its_own_cluster_s_forwards() {
    let core = core_with(Source::Fake(2), short()).await;
    let ids = core.catalog.cluster_ids();
    let (first, second) = (Core::frame_of(&ids[0]), Core::frame_of(&ids[1]));
    let target = "ns/pod/web?port=80";
    let started = route(&core, &first, Method::POST, target).await;
    assert_eq!(started.status(), StatusCode::OK);
    let local = body(&started)["port"].clone();
    assert_eq!(
        body(&route(&core, &second, Method::GET, target).await),
        json!({"port": null})
    );
    assert_eq!(
        route(&core, &second, Method::DELETE, target).await.status(),
        StatusCode::OK
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        body(&route(&core, &first, Method::GET, target).await),
        json!({"port": local})
    );
}

// ---------------------------------------------------------------------------
// The bundled kubectl on the kind cluster, by hand (research R3, R10)

/// `kubectl` with the kind kubeconfig, never the user's.
fn kind_kubectl(kubeconfig: &Path, args: &[&str], input: Option<&str>) -> String {
    use std::io::Write;
    let mut command =
        std::process::Command::new(Path::new(env!("CARGO_MANIFEST_DIR")).join(BUNDLED_KUBECTL));
    command
        .env_remove("KUBECONFIG")
        .arg("--kubeconfig")
        .arg(kubeconfig)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "kubectl {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `GET /health` on the local port, off the runtime's threads.
async fn health(port: u16) -> String {
    tokio::task::spawn_blocking(move || health_blocking(port))
        .await
        .unwrap()
}

fn health_blocking(port: u16) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    // What came before the end of the stream or the read's limit.
    let mut answer = Vec::new();
    let mut chunk = [0; 4096];
    while let Ok(read @ 1..) = stream.read(&mut chunk) {
        answer.extend_from_slice(&chunk[..read]);
    }
    String::from_utf8_lossy(&answer)
        .rsplit("\r\n\r\n")
        .next()
        .unwrap_or_default()
        .to_string()
}

// Several threads: the access the kubectl reaches runs in this runtime.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the kind cluster: FREELENS_KIND_KUBECONFIG=<file> cargo test --test port_forward -- --ignored"]
async fn the_bundled_kubectl_forwards_through_the_access_on_kind() {
    let Ok(kind) = std::env::var("FREELENS_KIND_KUBECONFIG") else {
        eprintln!("skipped: FREELENS_KIND_KUBECONFIG is not set");
        return;
    };
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join(BUNDLED_KUBECTL);
    if !bundled.exists() {
        eprintln!("skipped: no bundled kubectl at {}", bundled.display());
        return;
    }
    let kind = PathBuf::from(kind);
    let image = kind_kubectl(
        &kind,
        &[
            "-n",
            "kube-system",
            "get",
            "deployment",
            "coredns",
            "-o",
            "jsonpath={.spec.template.spec.containers[0].image}",
        ],
        None,
    );
    let manifest = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/port-forward/pf-echo.yaml"),
    )
    .unwrap()
    .replace("${COREDNS_IMAGE}", &image);
    kind_kubectl(&kind, &["apply", "-f", "-"], Some(&manifest));
    kind_kubectl(
        &kind,
        &[
            "-n",
            "pf-measure",
            "wait",
            "pod/pf-echo",
            "--for=condition=Ready",
            "--timeout=60s",
        ],
        None,
    );
    let core = core_with(Source::Kind(kind.clone()), Timing::default()).await;
    let id = core.id();

    // T004: the bundled kubectl's port-forward through the access.
    let access = core.tools.proxy_kubeconfig(&id).await.unwrap();
    let env = kube_tools::env::with_access(&shell(), &access.cache, core.tools.access().secret());
    let args: Vec<String> = [
        "--kubeconfig",
        &access.kubeconfig.to_string_lossy(),
        "--cache-dir",
        &access.cache.to_string_lossy(),
        "port-forward",
        "--address",
        "localhost",
        "-n",
        "pf-measure",
        "pod/pf-echo",
        "0:8080",
    ]
    .map(str::to_string)
    .to_vec();
    let direct = freelens_tauri::port_forward::kubectl::start(
        core.tools.bundled_kubectl(),
        &args,
        &env,
        "localhost",
        Timing::default(),
    )
    .await
    .unwrap();
    assert_eq!(health(direct.local_port).await, "OK");
    let mut child = direct.child;
    child.start_kill().unwrap();
    child.wait().await.unwrap();

    // T012: through the route, to the pod and to the service.
    let local = free_port();
    let targets = [
        "pf-measure/pod/pf-echo?port=8080&forwardPort=0".to_string(),
        format!("pf-measure/service/pf-echo?port=80&forwardPort={local}"),
    ];
    for target in &targets {
        let (status, answer) = start(&core, target).await;
        assert_eq!(status, StatusCode::OK, "{target}: {answer}");
        let port = u16::try_from(answer["port"].as_u64().unwrap()).unwrap();
        for _ in 0..20 {
            assert_eq!(health(port).await, "OK", "{target}");
        }
    }

    // How kubectl takes the deletion of its pod (research R4).
    let pid = core.forwards.pids()[0] as i32;
    let deleted = Instant::now();
    kind_kubectl(
        &kind,
        &[
            "-n",
            "pf-measure",
            "delete",
            "pod",
            "pf-echo",
            "--wait=false",
        ],
        None,
    );
    let mut ended = None;
    while deleted.elapsed() < Duration::from_secs(10) {
        if !alive(pid) {
            ended = Some(deleted.elapsed());
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    eprintln!(
        "kubectl after its pod was deleted: ended after {ended:?} (none within 10 s if None)"
    );
    drop(core);
    kind_kubectl(
        &kind,
        &["delete", "namespace", "pf-measure", "--wait=false"],
        None,
    );
}

/// The core's answers to the cases of SC-003 on the kind cluster, printed as
/// `answer <case> <status> <body>`, as `measure-port-forward.mjs answers`
/// prints the Electron build's.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the kind cluster: FREELENS_KIND_KUBECONFIG=<file> cargo test --test port_forward -- --ignored"]
async fn the_answers_on_kind() {
    let Ok(kind) = std::env::var("FREELENS_KIND_KUBECONFIG") else {
        eprintln!("skipped: FREELENS_KIND_KUBECONFIG is not set");
        return;
    };
    let kind = PathBuf::from(kind);
    let image = kind_kubectl(
        &kind,
        &[
            "-n",
            "kube-system",
            "get",
            "deployment",
            "coredns",
            "-o",
            "jsonpath={.spec.template.spec.containers[0].image}",
        ],
        None,
    );
    let manifest = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/port-forward/pf-echo.yaml"),
    )
    .unwrap()
    .replace("${COREDNS_IMAGE}", &image);
    kind_kubectl(&kind, &["apply", "-f", "-"], Some(&manifest));
    kind_kubectl(
        &kind,
        &[
            "-n",
            "pf-measure",
            "wait",
            "pod/pf-echo",
            "--for=condition=Ready",
            "--timeout=60s",
        ],
        None,
    );
    let core = core_with(Source::Kind(kind.clone()), Timing::default()).await;
    let print = |name: &str, response: Response<Vec<u8>>| {
        println!(
            "answer {name} {} {}",
            response.status().as_u16(),
            String::from_utf8_lossy(response.body())
        );
        body(&response)
    };
    let frame = core.frame();
    let route = |method: Method, target: String| {
        let (core, frame) = (&core, frame.clone());
        async move { route(core, &frame, method, &target).await }
    };
    let pod = "pf-measure/pod/pf-echo";
    let started = print(
        "running-start",
        route(
            Method::POST,
            format!("{pod}?port=8080&forwardPort=0&address=localhost"),
        )
        .await,
    );
    let local = started["port"].as_u64().unwrap();
    print(
        "running-get",
        route(Method::GET, format!("{pod}?port=8080&forwardPort={local}")).await,
    );
    print(
        "started-again",
        route(
            Method::POST,
            format!(
                "{pod}?port=8080&forwardPort={}&address=0.0.0.0",
                free_port()
            ),
        )
        .await,
    );
    print(
        "stop",
        route(
            Method::DELETE,
            format!("{pod}?port=8080&forwardPort={local}"),
        )
        .await,
    );
    tokio::time::sleep(Duration::from_millis(1500)).await;
    print(
        "stopped-get",
        route(Method::GET, format!("{pod}?port=8080&forwardPort={local}")).await,
    );
    print(
        "stop-without-forward",
        route(
            Method::DELETE,
            format!("{pod}?port=8080&forwardPort={local}"),
        )
        .await,
    );
    print(
        "no-such-pod",
        route(
            Method::POST,
            "pf-measure/pod/no-such-pod?port=8080&forwardPort=0&address=localhost".into(),
        )
        .await,
    );
    // Both addresses of localhost taken, so that kubectl can bind neither.
    let busy = free_port();
    let blockers = [
        std::net::TcpListener::bind(("127.0.0.1", busy)).unwrap(),
        std::net::TcpListener::bind(("::1", busy)).unwrap(),
    ];
    print(
        "local-port-in-use",
        route(
            Method::POST,
            format!("pf-measure/service/pf-echo?port=80&forwardPort={busy}&address=localhost"),
        )
        .await,
    );
    drop(blockers);
    print(
        "port-not-a-number",
        route(
            Method::POST,
            format!("{pod}?port=abc&forwardPort=0&address=localhost"),
        )
        .await,
    );
    let again = body(
        &route(
            Method::POST,
            format!("{pod}?port=8080&forwardPort=0&address=localhost"),
        )
        .await,
    )["port"]
        .as_u64()
        .unwrap();
    kind_kubectl(
        &kind,
        &[
            "-n",
            "pf-measure",
            "delete",
            "pod",
            "pf-echo",
            "--wait=true",
        ],
        None,
    );
    print(
        "pod-deleted-get",
        route(Method::GET, format!("{pod}?port=8080&forwardPort={again}")).await,
    );
    println!(
        "connection after the deletion: {:?}",
        health(u16::try_from(again).unwrap()).await
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    print(
        "pod-deleted-after-a-connection-get",
        route(Method::GET, format!("{pod}?port=8080&forwardPort={again}")).await,
    );
    drop(core);
    kind_kubectl(
        &kind,
        &["delete", "namespace", "pf-measure", "--wait=false"],
        None,
    );
}
