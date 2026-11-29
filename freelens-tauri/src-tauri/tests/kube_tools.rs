/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The kube tools of `specs/010-main-kube-tools`: the access through the
//! application (contracts/access.md), the `/api/stack` routes and the
//! channels (contracts/stack.md), and the version-matched kubectl
//! (contracts/kubectl.md), against the fake API server, a fake mirror and a
//! fake kubectl, and the bundled kubectl where it is present.

mod fake_api;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use fake_api::{
    Answer, Context, FakeApi, FakeKubectl, Tls, User, Version, fake_kubectl_script,
    kubectl_commands, temp_dir, write_fake_kubectl, write_kubeconfig,
};
use freelens_tauri::catalog::{Catalog, CatalogLog};
use freelens_tauri::cluster::Clusters;
use freelens_tauri::foundation::download::Trust;
use freelens_tauri::foundation::paths::BuildKind;
use freelens_tauri::foundation::shell_env::{Env, ShellEnv};
use freelens_tauri::frames::{self, Frames};
use freelens_tauri::kube_tools::access::Limits;
use freelens_tauri::kube_tools::kubectl::{
    Kubectl, Preparer, Progress, Settings, Versions, WhenBundleUnusable,
};
use freelens_tauri::kube_tools::{self, KubeTools, Paths};
use freelens_tauri::messaging::{Channels, Log, Messaging, routes};
use freelens_tauri::routes::{Env as RouteEnv, Routes};
use freelens_tauri::scheme::{Asset, State};
use freelens_tauri::stores::{Machine, StoreName, Stores};
use http::{HeaderMap, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

const MAIN: &str = "freelens-app://renderer.freelens.app";
const BUNDLED_KUBECTL: &str = "../../freelens/binaries/client/darwin/arm64/kubectl";

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The versions of the tests: `1.37` is the bundled `1.37.2`, `1.36` maps to
/// `1.36.6`, pinned to `pin`.
fn versions(pin_1_36_6: &str) -> Versions {
    Versions::new(
        vec![
            ("1.35".into(), "1.35.10".into()),
            ("1.36".into(), "1.36.6".into()),
            ("1.37".into(), "1.37.2".into()),
        ],
        json!({
            "1.36.6": {"darwin/arm64": {"url": "u", "sha256": pin_1_36_6}},
            "1.37.2": {"darwin/arm64": {"url": "u", "sha256": "pin-of-the-bundled"}},
        }),
        "1.37.2",
    )
}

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

struct Core {
    api: FakeApi,
    dir: PathBuf,
    data_dir: PathBuf,
    bin: PathBuf,
    catalog: Catalog,
    stores: Stores,
    clusters: Clusters,
    frames: Frames,
    messaging: Messaging,
    routes: Routes,
    state: State,
    tools: KubeTools,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Core {
    fn id(&self) -> String {
        self.catalog.cluster_ids()[0].clone()
    }

    fn frame(&self) -> String {
        format!("freelens-app://{}.renderer.freelens.app", self.id())
    }

    fn log_text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }
}

struct Options {
    tls: Tls,
    user: User,
    kubectl: FakeKubectl,
    limits: Limits,
    namespace: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tls: Tls::None,
            user: User::Token(fake_api::TOKEN.into()),
            kubectl: FakeKubectl::of("v1.37.2", "{\"kind\":\"ConfigMap\"}"),
            limits: Limits::default(),
            namespace: None,
        }
    }
}

/// A core of one cluster at the fake API server, connected, with the fake
/// kubectl as the bundled one.
async fn core(options: Options) -> Core {
    let dir = temp_dir("kube-tools");
    let api = FakeApi::start(options.tls, &dir).await;
    let file = dir.join("kubeconfig");
    let mut context = Context::new("a", &api, options.user);
    context.namespace = options.namespace;
    context.trust_ca = options.tls != Tls::None;
    write_kubeconfig(&file, Some(&api), &[context]);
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
    write_fake_kubectl(&bin, "kubectl", &options.kubectl);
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
        versions("no-pin"),
        Trust::Platform,
        options.limits,
    );
    kube_tools::register_channels(&mut channels, &tools).unwrap();
    let mut routes = Routes::default();
    kube_tools::register_routes(&mut routes, &tools).unwrap();
    let state = State {
        catalog: catalog.clone(),
        open_cluster: None,
        log: Box::new(|_| {}),
    };
    catalog.start();
    tokio::time::timeout(Duration::from_secs(10), catalog.scanned())
        .await
        .unwrap();
    let core = Core {
        api,
        dir,
        data_dir,
        bin,
        catalog,
        stores,
        clusters,
        frames,
        messaging: channels.build(),
        routes,
        state,
        tools,
        lines,
    };
    core.api.serve_a_cluster();
    core.clusters
        .connection(&core.id())
        .unwrap()
        .activate(false)
        .await;
    assert!(!core.clusters.state(&core.id()).unwrap().disconnected);
    core.api.clear_requests();
    core
}

// ---------------------------------------------------------------------------
// A tool's client of the listener

struct Sent {
    status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Sent {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn certificate_der(pem: &str) -> CertificateDer<'static> {
    let base64: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    CertificateDer::from(
        base64::engine::general_purpose::STANDARD
            .decode(base64)
            .unwrap(),
    )
}

/// Trusts exactly the listener's certificate, as kubectl does through the
/// proxy kubeconfig's `certificate-authority-data`; webpki refuses a
/// certificate authority as the server's own, which Go's verifier accepts.
#[derive(Debug)]
struct Pinned {
    certificate: CertificateDer<'static>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() == self.certificate.as_ref() {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "not the listener's certificate".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Opens a TLS connection to the listener, trusting its certificate; the
/// connection's task, which aborting closes as a tool that goes away does.
async fn connect_tool(
    tools: &KubeTools,
) -> (
    hyper::client::conn::http1::SendRequest<Full<Bytes>>,
    tokio::task::JoinHandle<()>,
) {
    let port = tools.access().bound().expect("a listener");
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned {
            certificate: certificate_der(tools.access().certificate_pem()),
            provider,
        }))
        .with_no_client_auth();
    let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let tls = TlsConnector::from(Arc::new(config))
        .connect(
            ServerName::IpAddress(std::net::Ipv4Addr::LOCALHOST.into()),
            tcp,
        )
        .await
        .unwrap();
    let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    let connection = tokio::spawn(async move {
        let _ = connection.await;
    });
    (sender, connection)
}

/// A request as a tool sends it: the host of the listener and the secret,
/// unless `headers` names them.
fn tool_request(
    tools: &KubeTools,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Request<Full<Bytes>> {
    let port = tools.access().bound().expect("a listener");
    let mut builder = Request::builder().method(method).uri(path);
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        builder = builder.header(header::HOST, format!("127.0.0.1:{port}"));
    }
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("authorization"))
    {
        builder = builder.header(
            header::AUTHORIZATION,
            format!("Bearer {}", tools.access().secret()),
        );
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}

async fn send_tool(
    tools: &KubeTools,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Sent {
    let (mut sender, _connection) = connect_tool(tools).await;
    let response = sender
        .send_request(tool_request(tools, method, path, headers, body))
        .await
        .unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    Sent {
        status,
        headers,
        body,
    }
}

/// A streamed request: the answer, and the connection's task.
async fn open_tool(
    tools: &KubeTools,
    path: &str,
) -> (Response<Incoming>, tokio::task::JoinHandle<()>) {
    let (mut sender, connection) = connect_tool(tools).await;
    let response = sender
        .send_request(tool_request(tools, Method::GET, path, &[], ""))
        .await
        .unwrap();
    (response, connection)
}

// ---------------------------------------------------------------------------
// The access (contracts/access.md)

#[tokio::test]
async fn nothing_listens_before_a_tool_needs_the_access_and_the_loopback_address_after() {
    let core = core(Options::default()).await;
    assert_eq!(core.tools.access().bound(), None);
    let paths = core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    let port = core.tools.access().bound().unwrap();
    assert!(paths.kubeconfig.exists());
    assert!(
        core.log_text()
            .contains(&format!("listening on 127.0.0.1:{port}"))
    );
    // A second cluster need opens no second listener.
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    assert_eq!(core.tools.access().bound(), Some(port));
}

/// A refusal of the checks table: what, the path, the headers, the status
/// and the body.
type Refusal<'a> = (&'a str, String, Vec<(&'a str, &'a str)>, u16, &'a str);

#[tokio::test]
async fn each_check_refuses_with_its_answer_and_reaches_no_api_server() {
    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    let id = core.id();
    let api_path = format!("/{id}/api/v1/namespaces");
    let wrong_secret = format!("Bearer {}", "0".repeat(64));
    let cases: Vec<Refusal> = vec![
        (
            "not normalized",
            format!("/{id}/api/%2e%2e/v1"),
            vec![],
            400,
            "Bad Request",
        ),
        (
            "another host",
            api_path.clone(),
            vec![("host", "localhost:1")],
            403,
            "Forbidden",
        ),
        (
            "an origin",
            api_path.clone(),
            vec![("origin", "https://evil.example")],
            403,
            "Forbidden",
        ),
        (
            "no secret",
            api_path.clone(),
            vec![("authorization", "")],
            403,
            "Forbidden",
        ),
        (
            "a wrong secret",
            api_path.clone(),
            vec![("authorization", wrong_secret.as_str())],
            403,
            "Forbidden",
        ),
        (
            "an unknown cluster",
            "/no-such-cluster/api/v1/namespaces".into(),
            vec![],
            404,
            "Not Found",
        ),
    ];
    for (what, path, headers, status, body) in cases {
        let sent = send_tool(&core.tools, Method::GET, &path, &headers, "").await;
        assert_eq!(sent.status, status, "{what}");
        assert_eq!(sent.text(), body, "{what}");
        assert_eq!(sent.headers[header::CACHE_CONTROL], "no-store", "{what}");
    }
    assert!(core.api.requests().is_empty());
    assert!(
        core.log_text()
            .contains("[KUBE-TOOLS]: refused a request: no secret, or a wrong one")
    );
    assert!(!core.log_text().contains(core.tools.access().secret()));
}

#[tokio::test]
async fn a_disconnected_cluster_gets_the_503_and_keeps_its_proxy_kubeconfig() {
    let core = core(Options::default()).await;
    let paths = core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    core.clusters.disconnect(&core.id());
    let sent = send_tool(
        &core.tools,
        Method::GET,
        &format!("/{}/api/v1/namespaces", core.id()),
        &[],
        "",
    )
    .await;
    assert_eq!(sent.status, 503);
    let status: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(
        status["message"],
        format!("Cluster {} is not connected", core.id())
    );
    assert!(paths.kubeconfig.exists());
    assert!(core.api.requests().is_empty());
}

/// The path of kubectl's exec of `sh` in pod `p`.
const EXEC: &str = "/api/v1/namespaces/default/pods/p/exec";

/// An upgrade request of a tool on a connection that can switch protocols;
/// the answer and, on `101`, the joined connection.
async fn upgrade_tool(
    core: &Core,
) -> (
    Response<Incoming>,
    Option<TokioIo<hyper::upgrade::Upgraded>>,
) {
    let port = core.tools.access().bound().expect("a listener");
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned {
            certificate: certificate_der(core.tools.access().certificate_pem()),
            provider,
        }))
        .with_no_client_auth();
    let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let tls = TlsConnector::from(Arc::new(config))
        .connect(
            ServerName::IpAddress(std::net::Ipv4Addr::LOCALHOST.into()),
            tcp,
        )
        .await
        .unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let mut response = sender
        .send_request(tool_request(
            &core.tools,
            Method::POST,
            &format!("/{}{EXEC}?command=sh&stdin=true", core.id()),
            &[
                ("connection", "Upgrade"),
                ("upgrade", "SPDY/3.1"),
                ("x-stream-protocol-version", "v4.channel.k8s.io"),
            ],
            "",
        ))
        .await
        .unwrap();
    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        return (response, None);
    }
    let upgraded = hyper::upgrade::on(&mut response).await.unwrap();
    (response, Some(TokioIo::new(upgraded)))
}

#[tokio::test]
async fn an_upgrade_reaches_the_api_server_with_the_context_s_credentials_and_joins_the_connections()
 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    core.api.set(
        "POST",
        EXEC,
        Answer::Upgrade {
            protocol: "SPDY/3.1".into(),
        },
    );
    let (response, upgraded) = upgrade_tool(&core).await;
    assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);
    assert_eq!(response.headers()[header::UPGRADE], "SPDY/3.1");
    let mut stream = upgraded.unwrap();
    stream.write_all(b"ping from the tool").await.unwrap();
    let mut echoed = [0u8; 18];
    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut echoed))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&echoed, b"ping from the tool");
    let recorded = &core.api.requests_of(EXEC)[0];
    assert_eq!(recorded.query.as_deref(), Some("command=sh&stdin=true"));
    assert_eq!(recorded.header("upgrade"), Some("SPDY/3.1"));
    assert_eq!(
        recorded.header("x-stream-protocol-version"),
        Some("v4.channel.k8s.io")
    );
    assert_eq!(
        recorded.header("authorization"),
        Some(format!("Bearer {}", fake_api::TOKEN).as_str())
    );
    // The cluster's disconnect ends the joined connections.
    core.clusters.disconnect(&core.id());
    let mut rest = Vec::new();
    let ended = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut rest)).await;
    assert!(ended.is_ok(), "the connection outlived the disconnect");
}

#[tokio::test]
async fn an_upgrade_the_api_server_refuses_gets_its_answer() {
    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    core.api.set(
        "POST",
        EXEC,
        Answer::status(403, "Forbidden", "pods \"p\" is forbidden"),
    );
    let (response, upgraded) = upgrade_tool(&core).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(upgraded.is_none());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let status: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(status["message"], "pods \"p\" is forbidden");
}

#[tokio::test]
async fn a_request_reaches_the_api_server_with_the_context_s_credentials_and_never_the_secret() {
    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    core.api.set(
        "POST",
        "/api/v1/namespaces/default/configmaps",
        Answer::json(201, json!({"kind": "ConfigMap"})).with_header("x-answer", "kept"),
    );
    let sent = send_tool(
        &core.tools,
        Method::POST,
        &format!(
            "/{}/api/v1/namespaces/default/configmaps?fieldManager=kubectl",
            core.id()
        ),
        &[
            ("content-type", "application/json"),
            ("cookie", "a=b"),
            ("x-request", "kept"),
        ],
        "{\"kind\":\"ConfigMap\"}",
    )
    .await;
    assert_eq!(sent.status, 201);
    assert_eq!(sent.headers["x-answer"], "kept");
    assert_eq!(sent.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(sent.body, b"{\"kind\":\"ConfigMap\"}");
    let recorded = &core
        .api
        .requests_of("/api/v1/namespaces/default/configmaps")[0];
    assert_eq!(recorded.method, "POST");
    assert_eq!(recorded.query.as_deref(), Some("fieldManager=kubectl"));
    assert_eq!(recorded.body, b"{\"kind\":\"ConfigMap\"}");
    assert_eq!(
        recorded.header("authorization"),
        Some(format!("Bearer {}", fake_api::TOKEN).as_str())
    );
    assert_eq!(recorded.header("content-type"), Some("application/json"));
    assert_eq!(recorded.header("x-request"), Some("kept"));
    assert_eq!(recorded.header("cookie"), None);
    for request in core.api.requests() {
        for (_, value) in &request.headers {
            assert!(!value.contains(core.tools.access().secret()));
        }
    }
}

#[tokio::test]
async fn a_watch_streams_to_the_tool_and_ends_upstream_when_the_tool_goes() {
    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    let stream = core.api.stream("/api/v1/pods");
    let (response, connection) =
        open_tool(&core.tools, &format!("/{}/api/v1/pods?watch=1", core.id())).await;
    assert_eq!(response.status(), StatusCode::OK);
    stream.wait_opened(1).await;
    stream.send("{\"type\":\"ADDED\"}\n");
    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(frame.into_data().unwrap(), "{\"type\":\"ADDED\"}\n");
    drop(body);
    connection.abort();
    stream.wait_active_at_most(0).await;
}

#[tokio::test]
async fn a_disconnect_ends_a_watch_in_flight() {
    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    let stream = core.api.stream("/api/v1/pods");
    let (response, _connection) =
        open_tool(&core.tools, &format!("/{}/api/v1/pods?watch=1", core.id())).await;
    stream.wait_opened(1).await;
    core.clusters.disconnect(&core.id());
    let body = tokio::time::timeout(Duration::from_secs(5), response.into_body().collect())
        .await
        .unwrap();
    assert!(body.is_ok());
    stream.wait_active_at_most(0).await;
}

#[tokio::test]
async fn a_location_inside_the_api_server_is_rewritten_onto_the_cluster_s_path() {
    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    core.api.set(
        "GET",
        "/api/v1/moved",
        Answer::text(302, "").with_header("location", "/api/v1/here?x=1"),
    );
    let sent = send_tool(
        &core.tools,
        Method::GET,
        &format!("/{}/api/v1/moved", core.id()),
        &[],
        "",
    )
    .await;
    assert_eq!(sent.status, 302);
    assert_eq!(
        sent.headers[header::LOCATION],
        format!("/{}/api/v1/here?x=1", core.id()).as_str()
    );
}

#[tokio::test]
async fn an_error_before_the_head_is_a_500() {
    let core = core(Options::default()).await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    core.api
        .set("GET", "/api/v1/broken", Answer::DropBeforeHead);
    let sent = send_tool(
        &core.tools,
        Method::GET,
        &format!("/{}/api/v1/broken", core.id()),
        &[],
        "",
    )
    .await;
    assert_eq!(sent.status, 500);
    assert!(sent.text().starts_with("Oops, something went wrong.\n"));
}

#[tokio::test]
async fn quiet_requests_and_watches_end_at_their_limits() {
    let core = core(Options {
        limits: Limits {
            request: Duration::from_millis(300),
            watch: Duration::from_millis(900),
        },
        ..Options::default()
    })
    .await;
    core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    core.api.set("GET", "/api/v1/slow", Answer::Hang);
    let started = std::time::Instant::now();
    let sent = send_tool(
        &core.tools,
        Method::GET,
        &format!("/{}/api/v1/slow", core.id()),
        &[],
        "",
    )
    .await;
    assert_eq!(sent.status, 500);
    assert!(started.elapsed() < Duration::from_millis(850));
    let stream = core.api.stream("/api/v1/pods");
    let (response, _connection) = open_tool(
        &core.tools,
        &format!("/{}/api/v1/pods?watch=true", core.id()),
    )
    .await;
    stream.wait_opened(1).await;
    // Quiet for longer than the request limit, shorter than the watch's.
    tokio::time::sleep(Duration::from_millis(500)).await;
    stream.send("{\"type\":\"ADDED\"}\n");
    let body = tokio::time::timeout(Duration::from_secs(5), response.into_body().collect())
        .await
        .unwrap()
        .unwrap()
        .to_bytes();
    assert_eq!(&body[..], b"{\"type\":\"ADDED\"}\n");
}

#[tokio::test]
async fn the_proxy_kubeconfig_follows_the_default_namespace_and_goes_with_the_cluster() {
    let core = core(Options {
        namespace: Some("from-the-context".into()),
        ..Options::default()
    })
    .await;
    let id = core.id();
    let paths = core.tools.proxy_kubeconfig(&id).await.unwrap();
    let namespace = || {
        let text = std::fs::read_to_string(&paths.kubeconfig).unwrap();
        freelens_tauri::catalog::kubeconfig::parse_yaml(&text)
            .unwrap()
            .unwrap()["contexts"][0]["context"]["namespace"]
            .clone()
    };
    assert_eq!(namespace(), "from-the-context");
    let mut model = core.stores.model(StoreName::Cluster);
    for entry in model["clusters"].as_array_mut().unwrap() {
        if entry["id"] == id.as_str() {
            entry["preferences"]["defaultNamespace"] = json!("from-the-setting");
        }
    }
    assert!(core.stores.update(StoreName::Cluster, model));
    assert_eq!(namespace(), "from-the-setting");
    core.clusters.delete(&id, &core.frames, &core.data_dir);
    assert!(!paths.kubeconfig.exists());
    assert!(!paths.cache.exists());
}

#[tokio::test]
async fn a_cluster_leaving_the_catalog_takes_its_proxy_kubeconfig() {
    let core = core(Options::default()).await;
    let paths = core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    write_kubeconfig(&core.dir.join("kubeconfig"), Some(&core.api), &[]);
    for _ in 0..200 {
        if !paths.kubeconfig.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!paths.kubeconfig.exists());
    assert!(!paths.cache.exists());
}

fn bundled_kubectl() -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(BUNDLED_KUBECTL);
    if path.exists() {
        Some(path)
    } else {
        eprintln!("skipped: no bundled kubectl at {}", path.display());
        None
    }
}

#[tokio::test]
async fn the_bundled_kubectl_reaches_the_cluster_through_the_listener_with_no_credential_of_its_own()
 {
    let Some(kubectl) = bundled_kubectl() else {
        return;
    };
    let core = core(Options::default()).await;
    core.api.set(
        "GET",
        "/api/v1/namespaces",
        Answer::json(
            200,
            json!({"kind": "NamespaceList", "apiVersion": "v1", "metadata": {"resourceVersion": "1"},
                   "items": [{"kind": "Namespace", "apiVersion": "v1", "metadata": {"name": "default"}},
                             {"kind": "Namespace", "apiVersion": "v1", "metadata": {"name": "kube-system"}}]}),
        ),
    );
    let paths = core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    let mut base = shell();
    base.insert("HOME".into(), core.dir.display().to_string());
    let env = kube_tools::env::with_access(&base, &paths.cache, core.tools.access().secret());
    let output = tokio::process::Command::new(&kubectl)
        .args(["--kubeconfig".as_ref(), paths.kubeconfig.as_os_str()])
        .args(["--cache-dir".as_ref(), paths.cache.as_os_str()])
        .args(["get", "--raw", "/version"])
        .env_clear()
        .envs(&env)
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("v1.37.0"));
    let output = tokio::process::Command::new(&kubectl)
        .args(["--kubeconfig".as_ref(), paths.kubeconfig.as_os_str()])
        .args(["--cache-dir".as_ref(), paths.cache.as_os_str()])
        .args(["get", "namespaces", "-o", "name"])
        .env_clear()
        .envs(&env)
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "namespace/default\nnamespace/kube-system\n"
    );
    let recorded = &core.api.requests_of("/version")[0];
    assert_eq!(
        recorded.header("authorization"),
        Some(format!("Bearer {}", fake_api::TOKEN).as_str())
    );
    // Without the secret in its environment, kubectl reaches nothing.
    core.api.clear_requests();
    let mut without_secret = shell();
    without_secret.insert("HOME".into(), core.dir.display().to_string());
    let output = tokio::process::Command::new(&kubectl)
        .args(["--kubeconfig".as_ref(), paths.kubeconfig.as_os_str()])
        .args(["--cache-dir".as_ref(), paths.cache.as_os_str()])
        .args(["get", "--raw", "/version"])
        .env_clear()
        .envs(without_secret)
        .output()
        .await
        .unwrap();
    assert!(!output.status.success());
    assert!(core.api.requests().is_empty());
}

#[tokio::test]
async fn no_credential_and_no_secret_reach_a_file_a_log_line_or_a_view() {
    let core = core(Options::default()).await;
    let paths = core.tools.proxy_kubeconfig(&core.id()).await.unwrap();
    let applied = stack(&core, Method::POST, json!("kind: ConfigMap\n")).await;
    let secret = core.tools.access().secret().to_string();
    let base64 = |text: &str| base64::engine::general_purpose::STANDARD.encode(text);
    let mut seen = vec![
        std::fs::read_to_string(&paths.kubeconfig).unwrap(),
        core.log_text(),
        String::from_utf8_lossy(applied.body()).into_owned(),
    ];
    for entry in walk(&core.data_dir) {
        if let Ok(text) = std::fs::read_to_string(entry) {
            seen.push(text);
        }
    }
    for text in seen {
        for needle in [
            fake_api::TOKEN.to_string(),
            base64(fake_api::TOKEN),
            secret.clone(),
            base64(&secret),
        ] {
            assert!(!text.contains(&needle), "{needle} found");
        }
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

// ---------------------------------------------------------------------------
// The routes and channels (contracts/stack.md)

fn no_assets(_: &str) -> Option<Asset> {
    None
}

async fn route(core: &Core, host: &str, method: Method, body: Vec<u8>) -> Response<Vec<u8>> {
    let request = Request::builder()
        .method(method)
        .uri(format!("{host}/api/stack"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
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

async fn stack(core: &Core, method: Method, body: Value) -> Response<Vec<u8>> {
    route(core, &core.frame(), method, body.to_string().into_bytes()).await
}

fn text(response: &Response<Vec<u8>>) -> String {
    String::from_utf8_lossy(response.body()).into_owned()
}

#[tokio::test]
async fn post_stack_answers_each_row_of_its_table() {
    let core = core(Options::default()).await;
    let not_json = route(&core, &core.frame(), Method::POST, b"{".to_vec()).await;
    assert_eq!(not_json.status(), 500);
    assert_eq!(not_json.headers()[header::CONTENT_TYPE], "text/plain");
    assert_eq!(
        text(&not_json),
        "Oops, something went wrong.\nError: Invalid request payload JSON format"
    );
    let not_string = stack(&core, Method::POST, json!(42)).await;
    assert_eq!(not_string.status(), 400);
    assert_eq!(
        not_string.headers()[header::CONTENT_TYPE],
        "application/json"
    );
    assert_eq!(
        text(&not_string),
        r#"{"_original":42,"details":[{"message":"\"value\" must be a string","path":[],"type":"string.base","context":{"label":"value","value":42}}]}"#
    );
    let not_yaml = stack(&core, Method::POST, json!("kind: [")).await;
    assert_eq!(not_yaml.status(), 500);
    assert_eq!(not_yaml.headers()[header::CONTENT_TYPE], "text/plain");
    let applied = stack(
        &core,
        Method::POST,
        json!("apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: x\n  resourceVersion: '1'\n"),
    )
    .await;
    assert_eq!(applied.status(), 200);
    assert_eq!(applied.headers()[header::CACHE_CONTROL], "no-store");
    let answer: Value = serde_json::from_slice(applied.body()).unwrap();
    assert_eq!(answer["callWasSuccessful"], true);
    assert_eq!(
        answer["response"].as_str().unwrap().trim(),
        "{\"kind\":\"ConfigMap\"}"
    );
    let calls = kubectl_commands(&core.bin, "kubectl");
    assert_eq!(calls.len(), 1, "the YAML errors ran no kubectl");
    assert_eq!(calls[0].args[0], "apply");
    let proxy = core.tools.proxies().paths(&core.id());
    assert_eq!(calls[0].args[2], proxy.kubeconfig.display().to_string());
    assert_eq!(calls[0].mark, "shell");
    assert_eq!(
        calls[0].token_sha256.as_deref(),
        Some(sha256(core.tools.access().secret().as_bytes()).as_str())
    );
}

#[tokio::test]
async fn post_stack_answers_kubectl_s_failure_in_its_result() {
    let mut failing = FakeKubectl::of("v1.37.2", "");
    failing.code = 1;
    failing.stderr = "error: the server refused it".into();
    let core = core(Options {
        kubectl: failing,
        ..Options::default()
    })
    .await;
    let applied = stack(&core, Method::POST, json!("kind: ConfigMap\n")).await;
    assert_eq!(applied.status(), 200);
    let answer: Value = serde_json::from_slice(applied.body()).unwrap();
    assert_eq!(answer["callWasSuccessful"], false);
    assert_eq!(
        answer["error"].as_str().unwrap().trim(),
        "error: the server refused it"
    );
}

#[tokio::test]
async fn the_routes_are_the_cluster_frames_and_the_cluster_is_the_frame_s() {
    let core = core(Options::default()).await;
    let from_main = route(&core, MAIN, Method::POST, b"\"kind: Pod\"".to_vec()).await;
    assert_eq!(from_main.status(), 404);
    assert!(kubectl_commands(&core.bin, "kubectl").is_empty());
}

#[tokio::test]
async fn patch_stack_answers_each_row_of_its_table() {
    let core = core(Options::default()).await;
    for (body, message) in [
        (json!({"kind": "Pod"}), "\"name\" is required"),
        (json!({"name": "x", "kind": 1}), "\"kind\" must be a string"),
        (
            json!({"name": "x", "kind": "Pod", "ns": ""}),
            "\"ns\" is not allowed to be empty",
        ),
        (
            json!({"name": "x", "kind": "Pod", "patch": "x"}),
            "\"patch\" must be an array",
        ),
        (
            json!({"name": "x", "kind": "Pod", "patch": [], "other": 1}),
            "\"other\" is not allowed",
        ),
    ] {
        let refused = stack(&core, Method::PATCH, body.clone()).await;
        assert_eq!(refused.status(), 400, "{body}");
        let error: Value = serde_json::from_slice(refused.body()).unwrap();
        assert_eq!(error["details"][0]["message"], message);
        assert_eq!(error["_original"], body);
    }
    let not_json = route(&core, &core.frame(), Method::PATCH, b"{".to_vec()).await;
    assert_eq!(not_json.status(), 500);
    assert!(kubectl_commands(&core.bin, "kubectl").is_empty());
    let patched = stack(
        &core,
        Method::PATCH,
        json!({"name": "x", "kind": "ConfigMap", "ns": "default", "patch": [{"op": "add", "path": "/data/a", "value": "b"}]}),
    )
    .await;
    assert_eq!(patched.status(), 200);
    assert_eq!(patched.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(text(&patched).trim(), "{\"kind\":\"ConfigMap\"}");
    let args = &kubectl_commands(&core.bin, "kubectl")[0].args;
    assert_eq!(
        &args[4..],
        [
            "patch",
            "ConfigMap",
            "x",
            "--namespace",
            "default",
            "--type",
            "json",
            "--patch",
            "[{\"op\":\"add\",\"path\":\"/data/a\",\"value\":\"b\"}]",
            "-o",
            "json",
        ]
    );
    let without_namespace = stack(
        &core,
        Method::PATCH,
        json!({"name": "x", "kind": "ConfigMap", "patch": []}),
    )
    .await;
    assert_eq!(without_namespace.status(), 200);
    let args = &kubectl_commands(&core.bin, "kubectl")[1].args;
    assert!(!args.contains(&"--namespace".to_string()));
}

#[tokio::test]
async fn patch_stack_answers_kubectl_s_failure_with_a_500() {
    let mut failing = FakeKubectl::of("v1.37.2", "");
    failing.code = 1;
    failing.stderr = "error: not found".into();
    let core = core(Options {
        kubectl: failing,
        ..Options::default()
    })
    .await;
    let patched = stack(
        &core,
        Method::PATCH,
        json!({"name": "x", "kind": "Pod", "patch": []}),
    )
    .await;
    assert_eq!(patched.status(), 500);
    assert_eq!(patched.headers()[header::CONTENT_TYPE], "text/plain");
    assert_eq!(text(&patched).trim(), "error: not found");
}

async fn channel(core: &Core, host: &str, channel: &str, payload: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("{host}/ipc/request"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(
            json!({"channel": channel, "payload": payload})
                .to_string()
                .into_bytes(),
        )
        .unwrap();
    let response = routes::handle(request, &core.catalog, &core.messaging).await;
    let status = response.status();
    let body = if response.body().is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(response.body()).unwrap()
    };
    (status, body)
}

#[tokio::test]
async fn the_channels_answer_each_row_of_their_table() {
    let core = core(Options::default()).await;
    let id = core.id();
    let (_, unknown) = channel(
        &core,
        MAIN,
        "kubectl-apply-all",
        json!({"clusterId": "no-such-cluster", "resources": ["a: 1"], "extraArgs": []}),
    )
    .await;
    assert_eq!(
        unknown["payload"],
        json!({"callWasSuccessful": false, "error": "No cluster found for clusterId=\"no-such-cluster\""})
    );
    let (status, refused) = channel(
        &core,
        &core.frame(),
        "kubectl-apply-all",
        json!({"clusterId": "another-cluster", "resources": ["a: 1"]}),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("answered only for the sending frame's own cluster"),
        "{refused}"
    );
    let (_, applied) = channel(
        &core,
        &core.frame(),
        "kubectl-apply-all",
        json!({"clusterId": id, "resources": ["a: 1\n", "b: 2\n"]}),
    )
    .await;
    assert_eq!(applied["payload"]["callWasSuccessful"], true);
    let (_, deleted) = channel(
        &core,
        MAIN,
        "kubectl-delete-all",
        json!({"clusterId": id, "resources": ["a: 1\n"]}),
    )
    .await;
    assert_eq!(deleted["payload"]["callWasSuccessful"], true);
    let (_, with_args) = channel(
        &core,
        MAIN,
        "kubectl-apply-all",
        json!({"clusterId": id, "resources": ["a: 1\n"], "extraArgs": ["--dry-run=server"]}),
    )
    .await;
    assert_eq!(with_args["payload"]["callWasSuccessful"], true);
    let calls = kubectl_commands(&core.bin, "kubectl");
    assert_eq!(calls.len(), 3, "the refused and unknown ones ran nothing");
    assert_eq!(calls[0].args[0], "apply");
    assert_eq!(&calls[0].args[5..8], ["-o", "json", "-f"]);
    assert_eq!(
        calls[0].modes,
        [("0.yaml".to_string(), 0o600), ("1.yaml".to_string(), 0o600)]
    );
    assert_eq!(calls[1].args[0], "delete");
    assert_eq!(calls[1].args[5], "-f");
    assert_eq!(&calls[2].args[5..7], ["--dry-run=server", "-f"]);
    assert!(
        std::fs::read_dir(core.dir.join("tmp"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[tokio::test]
async fn a_channel_s_failure_keeps_what_follows_the_file_s_name() {
    let mut failing = FakeKubectl::of("v1.37.2", "");
    failing.code = 1;
    failing.stderr =
        "error: error validating \"/tmp/x/0.yaml\": error validating data: kind not set".into();
    let core = core(Options {
        kubectl: failing,
        ..Options::default()
    })
    .await;
    let (_, applied) = channel(
        &core,
        MAIN,
        "kubectl-apply-all",
        json!({"clusterId": core.id(), "resources": ["a: 1\n"]}),
    )
    .await;
    assert_eq!(applied["payload"]["callWasSuccessful"], false);
    assert_eq!(
        applied["payload"]["error"].as_str().unwrap().trim(),
        "error validating data: kind not set"
    );
}

// ---------------------------------------------------------------------------
// The version-matched kubectl (contracts/kubectl.md), ported from
// pc/main/kubectl/kubectl.test.ts

struct Prep {
    dir: PathBuf,
    mirror: FakeApi,
    bundled: PathBuf,
    preparer: Arc<Preparer>,
    lines: Arc<Mutex<Vec<String>>>,
    /// The bytes a correct download of `1.36.6` serves, and their digest.
    good: Vec<u8>,
}

const MIRROR_PATH: &str = "/release/v1.36.6/bin/darwin/arm64/kubectl";

async fn prep_with(bundled: FakeKubectl) -> Prep {
    let dir = temp_dir("kubectl");
    let mirror = FakeApi::start(Tls::None, &dir).await;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let bundled = write_fake_kubectl(&bin, "kubectl", &bundled);
    let good =
        fake_kubectl_script(&dir, "downloaded", &FakeKubectl::of("v1.36.6", "")).into_bytes();
    let data = dir.join("data");
    let (log, lines) = logger();
    let preparer = Preparer::new(
        Arc::new(versions(&sha256(&good))),
        bundled.clone(),
        data.join("binaries").join("kubectl"),
        Trust::Platform,
        log,
    );
    Prep {
        dir,
        mirror,
        bundled,
        preparer,
        lines,
        good,
    }
}

async fn prep() -> Prep {
    prep_with(FakeKubectl::of("v1.37.2", "")).await
}

impl Prep {
    fn settings(&self) -> Settings {
        Settings {
            download: true,
            mirror: "custom".into(),
            custom_mirror: format!("{}/release/", self.mirror.url()),
            ..Settings::default()
        }
    }

    fn kubectl(&self, cluster_version: &str) -> Kubectl {
        Kubectl::new(
            Arc::clone(&self.preparer),
            self.settings(),
            Some(cluster_version),
        )
    }

    fn serve(&self, bytes: &[u8]) {
        self.mirror.set(
            "GET",
            MIRROR_PATH,
            Answer::Paced {
                status: 200,
                chunks: bytes.chunks(64).map(<[u8]>::to_vec).collect(),
                pause: Duration::ZERO,
                length: true,
            },
        );
    }

    fn downloads(&self) -> usize {
        self.mirror.requests_of(MIRROR_PATH).len()
    }
}

/// The bytes downloaded so far and the total, when known.
type Downloaded = (u64, Option<u64>);

#[derive(Default, Clone)]
struct Reports {
    phases: Arc<Mutex<Vec<String>>>,
    problems: Arc<Mutex<Vec<String>>>,
    progress: Arc<Mutex<Vec<Downloaded>>>,
}

impl Reports {
    fn progress(&self) -> Progress {
        let (phases, problems, progress) = (
            Arc::clone(&self.phases),
            Arc::clone(&self.problems),
            Arc::clone(&self.progress),
        );
        Progress {
            on_phase: Some(Arc::new(move |phase: &str| {
                phases.lock().unwrap().push(phase.into())
            })),
            on_download: Some(Arc::new(move |done, total| {
                progress.lock().unwrap().push((done, total))
            })),
            on_problem: Some(Arc::new(move |problem: &str| {
                problems.lock().unwrap().push(problem.into())
            })),
        }
    }

    fn phases(&self) -> Vec<String> {
        self.phases.lock().unwrap().clone()
    }

    fn problems(&self) -> Vec<String> {
        self.problems.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn a_pinned_download_is_put_in_place_executable_with_its_phases_and_progress() {
    let prep = prep().await;
    prep.serve(&prep.good.clone());
    let kubectl = prep.kubectl("v1.36.0");
    let reports = Reports::default();
    let path = kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, kubectl.version_matched_path());
    assert_eq!(std::fs::read(&path).unwrap(), prep.good);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(
        reports.phases(),
        [
            "Downloading kubectl v1.36.6 ...",
            "Verifying kubectl v1.36.6 ..."
        ]
    );
    assert!(reports.problems().is_empty());
    let progress = reports.progress.lock().unwrap().clone();
    assert_eq!(
        progress.last(),
        Some(&(prep.good.len() as u64, Some(prep.good.len() as u64)))
    );
    assert_eq!(prep.downloads(), 1);
}

#[tokio::test]
async fn a_download_whose_digest_differs_by_one_byte_is_never_put_in_place_nor_run() {
    let prep = prep().await;
    let mut changed = prep.good.clone();
    let last = changed.len() - 2;
    changed[last] ^= 1;
    prep.serve(&changed);
    let kubectl = prep.kubectl("v1.36.0");
    let reports = Reports::default();
    let path = kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, prep.bundled);
    let leftovers: Vec<_> = std::fs::read_dir(kubectl.dir()).unwrap().collect();
    assert!(
        leftovers.is_empty(),
        "nothing left in the version directory"
    );
    let problems = reports.problems();
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with(
        "Failed to download kubectl v1.36.6 (Checksum mismatch for kubectl 1.36.6 downloaded from "
    ));
    assert!(problems[0].ends_with(") - using the bundled v1.37.2"));
    assert!(
        kubectl_commands(&prep.dir, "downloaded").is_empty(),
        "never run"
    );
}

#[tokio::test]
async fn a_download_that_does_not_match_leaves_an_existing_kubectl_as_it_was() {
    let prep = prep().await;
    let mut changed = prep.good.clone();
    changed[0] ^= 1;
    prep.serve(&changed);
    let kubectl = prep.kubectl("v1.36.0");
    std::fs::create_dir_all(kubectl.dir()).unwrap();
    std::fs::write(kubectl.version_matched_path(), "the kubectl already there").unwrap();
    let error = kubectl.download(&Progress::default()).await.unwrap_err();
    assert!(error.starts_with("Checksum mismatch for kubectl 1.36.6 downloaded from "));
    assert_eq!(
        std::fs::read_to_string(kubectl.version_matched_path()).unwrap(),
        "the kubectl already there"
    );
    assert_eq!(
        std::fs::read_dir(kubectl.dir()).unwrap().count(),
        1,
        "no temporary file left"
    );
}

#[tokio::test]
async fn a_failing_mirror_falls_back_to_the_bundled_kubectl_and_says_why() {
    let prep = prep().await;
    prep.mirror
        .set("GET", MIRROR_PATH, Answer::text(500, "down"));
    let reports = Reports::default();
    let kubectl = prep.kubectl("v1.36.0");
    let path = kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, prep.bundled);
    assert_eq!(
        reports.problems(),
        [
            "Failed to download kubectl v1.36.6 (Failed to download kubectl binary: Internal Server Error) - using the bundled v1.37.2"
        ]
    );
}

#[tokio::test]
async fn an_empty_download_is_refused() {
    let prep = prep().await;
    prep.mirror.set("GET", MIRROR_PATH, Answer::text(200, ""));
    let reports = Reports::default();
    let kubectl = prep.kubectl("v1.36.0");
    kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(
        reports.problems(),
        [
            "Failed to download kubectl v1.36.6 (Empty content of kubectl binary) - using the bundled v1.37.2"
        ]
    );
    assert!(!kubectl.version_matched_path().exists());
}

#[tokio::test(start_paused = true)]
async fn a_download_that_stalls_for_30_s_is_given_up() {
    let prep = prep().await;
    prep.mirror.set("GET", MIRROR_PATH, Answer::Hang);
    let reports = Reports::default();
    let kubectl = prep.kubectl("v1.36.0");
    kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(
        reports.problems(),
        [
            "Failed to download kubectl v1.36.6 (Failed to download kubectl binary: Operation stalled: no progress for 30s) - using the bundled v1.37.2"
        ]
    );
}

#[tokio::test]
async fn a_version_without_a_pin_is_never_requested_and_its_directory_is_still_made() {
    let prep = prep().await;
    let reports = Reports::default();
    let kubectl = prep.kubectl("v1.35.0");
    let path = kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, prep.bundled);
    assert!(prep.mirror.requests().is_empty());
    assert!(kubectl.dir().is_dir());
    assert_eq!(
        reports.problems(),
        [
            "No verified checksum is pinned for kubectl v1.35.10 on darwin/arm64, so it was not downloaded - using the bundled v1.37.2"
        ]
    );
    assert!(reports.phases().is_empty());
}

#[tokio::test]
async fn the_bundled_version_is_copied_into_its_directory_and_nothing_downloaded() {
    let prep = prep().await;
    let reports = Reports::default();
    let kubectl = prep.kubectl("v1.37.0");
    let path = kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, kubectl.version_matched_path());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        std::fs::read(&prep.bundled).unwrap()
    );
    // On one volume, a hard link to the bundled kubectl (research R6).
    use std::os::unix::fs::MetadataExt;
    assert_eq!(
        std::fs::metadata(&path).unwrap().ino(),
        std::fs::metadata(&prep.bundled).unwrap().ino()
    );
    assert!(prep.mirror.requests().is_empty());
    assert!(
        reports.phases().is_empty(),
        "no verification phase without a download"
    );
    assert!(
        reports.problems().is_empty(),
        "nothing said when everything works"
    );
}

#[tokio::test]
async fn a_kubectl_of_the_version_in_place_is_used_without_a_download() {
    let prep = prep().await;
    let kubectl = prep.kubectl("v1.36.0");
    std::fs::create_dir_all(kubectl.dir()).unwrap();
    write_fake_kubectl(kubectl.dir(), "kubectl", &FakeKubectl::of("v1.36.6", ""));
    let path = kubectl
        .path(&Progress::default(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, kubectl.version_matched_path());
    assert!(prep.mirror.requests().is_empty());
}

#[tokio::test]
async fn a_kubectl_in_place_that_fails_its_check_is_deleted_and_downloaded_again() {
    for version in [
        Version::Git("v1.36.5".into()),
        Version::Fail,
        Version::NotJson,
    ] {
        let prep = prep().await;
        prep.serve(&prep.good.clone());
        let kubectl = prep.kubectl("v1.36.0");
        std::fs::create_dir_all(kubectl.dir()).unwrap();
        let mut broken = FakeKubectl::of("", "");
        broken.version = version.clone();
        write_fake_kubectl(kubectl.dir(), "kubectl", &broken);
        let path = kubectl
            .path(&Progress::default(), WhenBundleUnusable::UsePath)
            .await
            .unwrap();
        assert_eq!(path, kubectl.version_matched_path(), "{version:?}");
        assert_eq!(std::fs::read(&path).unwrap(), prep.good, "{version:?}");
        assert_eq!(prep.downloads(), 1, "{version:?}");
    }
}

#[tokio::test]
async fn the_bundled_kubectl_is_never_deleted_and_an_unusable_one_says_so() {
    let mut broken = FakeKubectl::of("", "");
    broken.version = Version::Fail;
    let prep = prep_with(broken).await;
    let reports = Reports::default();
    let kubectl = prep.kubectl("v1.36.0");
    let path = kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, PathBuf::from("kubectl"));
    assert_eq!(
        reports.problems(),
        [
            "The bundled kubectl v1.37.2 is not usable, so kubectl v1.36.6 was not prepared - using whichever kubectl is on PATH"
        ]
    );
    assert!(prep.bundled.exists());
    let refused = kubectl
        .path(&Progress::default(), WhenBundleUnusable::Refuse)
        .await
        .unwrap_err();
    assert_eq!(
        refused,
        "The bundled kubectl v1.37.2 is not usable, so kubectl v1.36.6 was not prepared and Freelens has no kubectl of its own to run"
    );
    assert!(prep.mirror.requests().is_empty());
}

#[tokio::test]
async fn downloading_turned_off_gives_the_user_s_kubectl_or_the_bundled_one_with_no_request() {
    let prep = prep().await;
    let off = |path: Option<&str>| Settings {
        download: false,
        kubectl_path: path.map(str::to_string),
        ..prep.settings()
    };
    let mine = Kubectl::new(
        Arc::clone(&prep.preparer),
        off(Some("/my/kubectl")),
        Some("v1.36.0"),
    );
    assert_eq!(
        mine.path(&Progress::default(), WhenBundleUnusable::UsePath)
            .await
            .unwrap(),
        PathBuf::from("/my/kubectl")
    );
    let bundled = Kubectl::new(Arc::clone(&prep.preparer), off(None), Some("v1.36.0"));
    assert_eq!(
        bundled
            .path(&Progress::default(), WhenBundleUnusable::UsePath)
            .await
            .unwrap(),
        prep.bundled
    );
    assert!(prep.mirror.requests().is_empty());
    assert!(!bundled.dir().exists());
}

#[tokio::test]
async fn callers_at_once_share_one_download_and_a_late_one_hears_what_was_said() {
    let prep = prep().await;
    prep.mirror.set(
        "GET",
        MIRROR_PATH,
        Answer::Paced {
            status: 200,
            chunks: prep.good.chunks(64).map(<[u8]>::to_vec).collect(),
            pause: Duration::from_millis(40),
            length: true,
        },
    );
    let first = Reports::default();
    let late = Reports::default();
    let kubectl = prep.kubectl("v1.36.0");
    let other = prep.kubectl("v1.36.0");
    let (first_progress, late_progress) = (first.progress(), late.progress());
    let (one, two) = tokio::join!(
        kubectl.path(&first_progress, WhenBundleUnusable::UsePath),
        async {
            while first.phases().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            other
                .path(&late_progress, WhenBundleUnusable::UsePath)
                .await
        }
    );
    assert_eq!(one.unwrap(), kubectl.version_matched_path());
    assert_eq!(two.unwrap(), kubectl.version_matched_path());
    assert_eq!(prep.downloads(), 1);
    assert_eq!(late.phases()[0], "Downloading kubectl v1.36.6 ...");
}

#[tokio::test]
async fn a_failed_preparation_is_reported_once_to_every_caller_waiting_on_it() {
    let prep = prep().await;
    prep.mirror.set(
        "GET",
        MIRROR_PATH,
        Answer::Delayed(Duration::from_millis(300), Box::new(Answer::text(404, ""))),
    );
    let (a, b) = (Reports::default(), Reports::default());
    let (x, y) = (prep.kubectl("v1.36.0"), prep.kubectl("v1.36.0"));
    let (a_progress, b_progress) = (a.progress(), b.progress());
    let _ = tokio::join!(
        x.path(&a_progress, WhenBundleUnusable::UsePath),
        y.path(&b_progress, WhenBundleUnusable::UsePath)
    );
    assert_eq!(a.problems().len(), 1);
    assert_eq!(a.problems(), b.problems());
    assert_eq!(prep.downloads(), 1);
}

#[tokio::test]
async fn another_process_holding_the_lock_is_waited_for_and_its_kubectl_used() {
    let prep = prep().await;
    prep.serve(&prep.good.clone());
    let kubectl = prep.kubectl("v1.36.0");
    std::fs::create_dir_all(kubectl.dir()).unwrap();
    let real = std::fs::canonicalize(kubectl.dir()).unwrap();
    let lock = PathBuf::from(format!("{}.lock", real.display()));
    std::fs::create_dir(&lock).unwrap();
    let dir = kubectl.dir().to_path_buf();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        write_fake_kubectl(&dir, "kubectl", &FakeKubectl::of("v1.36.6", ""));
        std::fs::remove_dir(lock).unwrap();
    });
    let reports = Reports::default();
    let path = kubectl
        .path(&reports.progress(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, kubectl.version_matched_path());
    assert_eq!(
        reports.phases(),
        ["Waiting for another Freelens process to prepare kubectl v1.36.6 ..."]
    );
    assert_eq!(prep.downloads(), 0, "the other process's kubectl is used");
}

#[tokio::test]
async fn a_download_left_by_an_interrupted_run_is_neither_used_nor_in_the_way() {
    let prep = prep().await;
    prep.serve(&prep.good.clone());
    let kubectl = prep.kubectl("v1.36.0");
    std::fs::create_dir_all(kubectl.dir()).unwrap();
    let leftover = PathBuf::from(format!(
        "{}.download-0123456789abcdef",
        kubectl.version_matched_path().display()
    ));
    std::fs::write(&leftover, "half a binary").unwrap();
    let path = kubectl
        .path(&Progress::default(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    assert_eq!(path, kubectl.version_matched_path());
    assert_eq!(std::fs::read(&path).unwrap(), prep.good);
    assert_eq!(prep.downloads(), 1);
}

#[tokio::test]
async fn the_logs_name_the_versions_and_never_a_secret() {
    let prep = prep().await;
    prep.serve(&prep.good.clone());
    prep.kubectl("v1.36.0")
        .path(&Progress::default(), WhenBundleUnusable::UsePath)
        .await
        .unwrap();
    let lines = prep.lines.lock().unwrap().join("\n");
    assert!(lines.contains(
        "debug: Set kubectl version 1.36.6 for cluster version v1.36.0 using version map"
    ));
    assert!(lines.contains("Downloading kubectl 1.36.6 from "));
}
