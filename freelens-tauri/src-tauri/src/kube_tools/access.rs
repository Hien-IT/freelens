/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The access through the application (`specs/010-main-kube-tools`,
//! research R2 and R3, contracts/access.md): a listener on `127.0.0.1`,
//! opened when a tool first needs it, serving HTTP/1.1 over TLS with a
//! certificate made at startup, that refuses any request without the secret
//! of the run and forwards the rest to the cluster its path names, through
//! the client of spec 009. kubectl sends no credential over plain HTTP, hence
//! the TLS.

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http::header::{
    AUTHORIZATION, CONNECTION, CONTENT_TYPE, HOST, HeaderMap, HeaderValue, LOCATION, ORIGIN,
    UPGRADE,
};
use http::{Method, Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Frame, Incoming};
use hyper_util::rt::TokioIo;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;

use crate::catalog::Catalog;
use crate::cluster::api_kube::{
    forwarded_request_headers, forwarded_response_headers, is_normalized, is_watch, refusal,
    to_cluster_route,
};
use crate::cluster::client::REQUEST_LIMIT;
use crate::cluster::watch::INACTIVITY_LIMIT;
use crate::cluster::{ClientError, Clusters};
use crate::messaging::Log;

/// The body of an answer: whole, or streamed as the API server sends it.
type Body = BoxBody<Bytes, Infallible>;

/// How long a forwarded request may stay quiet: 30 s, 4 h for a watch, as the
/// Electron build's proxy has it.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub request: Duration,
    pub watch: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            request: REQUEST_LIMIT,
            watch: INACTIVITY_LIMIT,
        }
    }
}

/// 32 random bytes in hex, the secret of one run (`randomBytes(32)` of
/// `freelens-proxy-token.injectable.ts`).
pub fn new_secret() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the system's random source");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `tokenMatches`: an empty or missing value never matches; otherwise the
/// SHA-256 of both, compared without stopping at the first difference.
pub fn secret_matches(expected: &str, given: Option<&str>) -> bool {
    let Some(given) = given.filter(|given| !given.is_empty()) else {
        return false;
    };
    let expected = Sha256::digest(expected.as_bytes());
    let given = Sha256::digest(given.as_bytes());
    expected
        .iter()
        .zip(given.iter())
        .fold(0u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

/// The token of `Authorization: Bearer <token>`, the prefix exact.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

/// Whether the `Host` is the loopback address, with or without a port
/// (`hasAllowedHost` for a tool's request).
pub fn allowed_host(host: Option<&str>) -> bool {
    let Some(host) = host else {
        return false;
    };
    let port = host.strip_prefix("127.0.0.1");
    match port {
        Some("") => true,
        Some(port) => port
            .strip_prefix(':')
            .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())),
        None => false,
    }
}

/// The cluster a tool's path names, and the rest of the path, which goes to
/// the API server (`getClusterForRequest` for the loopback address).
pub fn split_cluster(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix('/')?;
    let (id, below) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    (!id.is_empty()).then_some((id, if below.is_empty() { "/" } else { below }))
}

/// Whether the request asks to switch protocols: kubectl's exec, attach and
/// port-forward.
fn is_upgrade(headers: &HeaderMap) -> bool {
    headers.contains_key(UPGRADE)
        || headers
            .get_all(CONNECTION)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
}

/// The certificate of the listener, made at startup and held in memory.
struct Certificate {
    pem: String,
    acceptor: TlsAcceptor,
}

/// A certificate's DER as PEM, as `rcgen`'s `pem` feature would write it.
fn pem(der: &[u8]) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let lines: Vec<&str> = encoded
        .as_bytes()
        .chunks(64)
        .map(|line| std::str::from_utf8(line).expect("base64 is ASCII"))
        .collect();
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        lines.join("\n")
    )
}

fn make_certificate() -> Result<Certificate, String> {
    let error = |error: rcgen::Error| error.to_string();
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(error)?;
    let mut params = rcgen::CertificateParams::new(vec!["localhost".to_string()]).map_err(error)?;
    params
        .subject_alt_names
        .push(rcgen::SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let mut name = rcgen::DistinguishedName::new();
    name.push(rcgen::DnType::CommonName, "Freelens Certificate Authority");
    name.push(rcgen::DnType::OrganizationName, "Freelens");
    params.distinguished_name = name;
    let now = rcgen::date_time_ymd(1970, 1, 1)
        + SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
    params.not_before = now - Duration::from_secs(60);
    params.not_after = now + Duration::from_secs(365 * 24 * 60 * 60);
    let certificate = params.self_signed(&key).map_err(error)?;
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|error| error.to_string())?
    .with_no_client_auth()
    .with_single_cert(
        vec![certificate.der().clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
    )
    .map_err(|error| error.to_string())?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Certificate {
        pem: pem(certificate.der()),
        acceptor: TlsAcceptor::from(Arc::new(config)),
    })
}

struct Inner {
    secret: String,
    certificate: Certificate,
    clusters: Clusters,
    catalog: Catalog,
    log: Log,
    limits: Limits,
    port: tokio::sync::Mutex<Option<u16>>,
    bound: std::sync::Mutex<Option<u16>>,
}

/// The listener, its certificate and the secret; shared, cheap to clone.
#[derive(Clone)]
pub struct Access {
    inner: Arc<Inner>,
}

impl Access {
    pub fn new(clusters: &Clusters, catalog: &Catalog, log: Log) -> Self {
        Self::with_limits(clusters, catalog, log, Limits::default())
    }

    /// `new` with other inactivity limits, for tests.
    pub fn with_limits(clusters: &Clusters, catalog: &Catalog, log: Log, limits: Limits) -> Self {
        let certificate = make_certificate().expect("a certificate made with ring");
        Self {
            inner: Arc::new(Inner {
                secret: new_secret(),
                certificate,
                clusters: clusters.clone(),
                catalog: catalog.clone(),
                log,
                limits,
                port: tokio::sync::Mutex::new(None),
                bound: std::sync::Mutex::new(None),
            }),
        }
    }

    /// The secret every request must carry.
    pub fn secret(&self) -> &str {
        &self.inner.secret
    }

    /// The certificate's PEM, which the proxy kubeconfig trusts.
    pub fn certificate_pem(&self) -> &str {
        &self.inner.certificate.pem
    }

    /// The port, once the listener is bound.
    pub fn bound(&self) -> Option<u16> {
        *self.inner.bound.lock().expect("the port lock")
    }

    /// The port of the listener, bound on the first call (FR-017).
    pub async fn listen(&self) -> Result<u16, String> {
        let mut port = self.inner.port.lock().await;
        if let Some(port) = *port {
            return Ok(port);
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|error| format!("Failed to listen on 127.0.0.1: {error}"))?;
        let bound = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        (self.inner.log)(&format!("[KUBE-TOOLS]: listening on 127.0.0.1:{bound}"));
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    return;
                };
                let inner = Arc::clone(&inner);
                tokio::spawn(async move {
                    let Ok(tls) = inner.certificate.acceptor.accept(tcp).await else {
                        return;
                    };
                    let service = hyper::service::service_fn(move |request| {
                        let inner = Arc::clone(&inner);
                        async move { Ok::<_, Infallible>(answer(&inner, request).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(tls), service)
                        .with_upgrades()
                        .await;
                });
            }
        });
        *port = Some(bound);
        *self.inner.bound.lock().expect("the port lock") = Some(bound);
        Ok(bound)
    }
}

fn whole(status: u16, headers: HeaderMap, body: Vec<u8>) -> Response<Body> {
    let mut response = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY))
        .body(Full::new(Bytes::from(body)).boxed())
        .expect("a valid response");
    *response.headers_mut() = headers;
    response.headers_mut().insert(
        http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    response
}

fn plain(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Response<Body> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    whole(status, headers, body.into())
}

/// One request of a tool, answered as contracts/access.md says.
async fn answer(inner: &Inner, request: Request<Incoming>) -> Response<Body> {
    let refuse = |why: &str| {
        (inner.log)(&format!("[KUBE-TOOLS]: refused a request: {why}"));
        plain(403, "text/plain", "Forbidden")
    };
    let (mut parts, body) = request.into_parts();
    // The tool's side of an upgrade, which the answer of `upgrade` completes.
    let on_upgrade = parts.extensions.remove::<hyper::upgrade::OnUpgrade>();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map_or("/", |target| target.as_str());
    if !is_normalized(path_and_query) {
        return plain(400, "text/plain", "Bad Request");
    }
    let host = parts.headers.get(HOST).and_then(|host| host.to_str().ok());
    if !allowed_host(host) || parts.headers.contains_key(ORIGIN) {
        return refuse("the host or the origin is not the loopback address");
    }
    if !secret_matches(&inner.secret, bearer(&parts.headers)) {
        return refuse("no secret, or a wrong one");
    }
    let Some((id, below)) = split_cluster(parts.uri.path()) else {
        return plain(404, "text/plain", "Not Found");
    };
    if inner.catalog.cluster(id).is_none() {
        return plain(404, "text/plain", "Not Found");
    }
    let target = match parts.uri.query() {
        Some(query) => format!("{below}?{query}"),
        None => below.to_string(),
    };
    let client = match inner.clusters.client(id).await {
        Ok(client) => client,
        Err(error) => {
            let (status, kind, body) = refusal(id, &error);
            return plain(status, kind, body);
        }
    };
    if is_upgrade(&parts.headers) {
        return upgrade(inner, id, &target, &parts, on_upgrade, client).await;
    }
    let Ok(sent) = body.collect().await.map(|body| body.to_bytes().to_vec()) else {
        return plain(400, "text/plain", "Bad Request");
    };
    let Ok(mut outgoing) = Request::builder()
        .method(parts.method.clone())
        .uri(target.as_str())
        .body(sent)
    else {
        return plain(400, "text/plain", "Bad Request");
    };
    *outgoing.headers_mut() = forwarded_request_headers(&parts.headers);
    let limit = if is_watch(parts.uri.query()) {
        inner.limits.watch
    } else {
        inner.limits.request
    };
    let response = match tokio::time::timeout(limit, client.send(outgoing)).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            let (status, kind, body) = refusal(id, &error);
            return plain(status, kind, body);
        }
        Err(_) => {
            let (status, kind, body) = refusal(id, &ClientError::Timeout);
            return plain(status, kind, body);
        }
    };
    let status = response.status().as_u16();
    let mut headers = forwarded_response_headers(response.headers());
    if (300..400).contains(&status)
        && let Some(location) = headers.get(LOCATION).and_then(|value| value.to_str().ok())
        && let Some(rewritten) =
            to_cluster_route(location, &target, client.server(), &format!("/{id}"))
        && let Ok(value) = HeaderValue::from_str(&rewritten)
    {
        headers.insert(LOCATION, value);
    }
    if parts.method == Method::HEAD {
        return whole(status, headers, Vec::new());
    }
    // The body as it arrives; it ends when the API server ends it, fails or
    // stays quiet past the limit, when the cluster is disconnected, or when
    // the tool goes away, which drops the receiver.
    let (sender, receiver) = mpsc::channel::<Bytes>(16);
    let mut upstream = response.into_body();
    tokio::spawn(async move {
        loop {
            let frame = tokio::select! {
                () = client.closed() => break,
                () = sender.closed() => break,
                frame = tokio::time::timeout(limit, upstream.frame()) => frame,
            };
            let Ok(Some(Ok(frame))) = frame else {
                break;
            };
            if let Ok(data) = frame.into_data()
                && sender.send(data).await.is_err()
            {
                break;
            }
        }
    });
    let mut response = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY))
        .body(BodyExt::boxed(Streamed(receiver)))
        .expect("a valid response");
    *response.headers_mut() = headers;
    response
}

/// An upgrade of a tool, as kubectl's exec and attach send it, passed through
/// as the Electron build's proxy passes it (`specs/005-terminal-pty`,
/// research R11): the request with the context's credentials and its
/// `Upgrade`, then, on `101`, the tool's connection and the API server's
/// joined until either ends or the cluster disconnects. Any other answer goes
/// back whole.
async fn upgrade(
    inner: &Inner,
    id: &str,
    target: &str,
    parts: &http::request::Parts,
    downstream: Option<hyper::upgrade::OnUpgrade>,
    client: crate::cluster::client::ClusterClient,
) -> Response<Body> {
    let Ok(mut outgoing) = Request::builder()
        .method(parts.method.clone())
        .uri(target)
        .body(Vec::new())
    else {
        return plain(400, "text/plain", "Bad Request");
    };
    let mut headers = forwarded_request_headers(&parts.headers);
    // The hop-by-hop headers that make it an upgrade.
    if let Some(protocol) = parts.headers.get(UPGRADE) {
        headers.insert(UPGRADE, protocol.clone());
    }
    headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
    *outgoing.headers_mut() = headers;
    let response = match tokio::time::timeout(inner.limits.request, client.send(outgoing)).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            let (status, kind, body) = refusal(id, &error);
            return plain(status, kind, body);
        }
        Err(_) => {
            let (status, kind, body) = refusal(id, &ClientError::Timeout);
            return plain(status, kind, body);
        }
    };
    let status = response.status();
    let mut headers = forwarded_response_headers(response.headers());
    if status != StatusCode::SWITCHING_PROTOCOLS {
        let body = response
            .into_body()
            .collect()
            .await
            .map(|body| body.to_bytes().to_vec())
            .unwrap_or_default();
        return whole(status.as_u16(), headers, body);
    }
    if let Some(protocol) = response.headers().get(UPGRADE) {
        headers.insert(UPGRADE, protocol.clone());
    }
    headers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
    let upstream = hyper::upgrade::on(response);
    tokio::spawn(async move {
        let Some(downstream) = downstream else {
            return;
        };
        let (Ok(upstream), Ok(downstream)) = tokio::join!(upstream, downstream) else {
            return;
        };
        let (mut upstream, mut downstream) = (TokioIo::new(upstream), TokioIo::new(downstream));
        tokio::select! {
            _ = tokio::io::copy_bidirectional(&mut downstream, &mut upstream) => {}
            () = client.closed() => {}
        }
    });
    let mut answer = Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .body(Full::new(Bytes::new()).boxed())
        .expect("a valid response");
    *answer.headers_mut() = headers;
    answer
}

/// The body of a forwarded answer, fed by the task that reads the API
/// server's; dropping it tells that task the tool is gone.
struct Streamed(mpsc::Receiver<Bytes>);

impl hyper::body::Body for Streamed {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|data| data.map(|data| Ok(Frame::data(data))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // pc/main/freelens-proxy/freelens-proxy-token.test.ts

    #[test]
    fn the_same_secret_matches() {
        let secret = new_secret();
        assert!(secret_matches(&secret, Some(&secret.clone())));
    }

    #[test]
    fn a_different_secret_of_the_same_length_does_not_match() {
        let secret = new_secret();
        let other = new_secret();
        assert_eq!(secret.len(), other.len());
        assert!(!secret_matches(&secret, Some(&other)));
    }

    #[test]
    fn a_secret_of_another_length_does_not_match() {
        let secret = new_secret();
        assert!(!secret_matches(&secret, Some(&secret[..10])));
        assert!(!secret_matches(&secret, Some(&format!("{secret}0"))));
    }

    #[test]
    fn an_empty_or_missing_secret_never_matches() {
        assert!(!secret_matches("", Some("")));
        assert!(!secret_matches(&new_secret(), None));
        assert!(!secret_matches(&new_secret(), Some("")));
    }

    #[test]
    fn the_secret_is_64_hex_characters_and_new_each_time() {
        let secret = new_secret();
        assert_eq!(secret.len(), 64);
        assert!(
            secret
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_ne!(secret, new_secret());
    }

    #[test]
    fn the_secret_is_read_from_a_bearer_authorization_only() {
        let mut headers = HeaderMap::new();
        assert_eq!(bearer(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer abc"));
        assert_eq!(bearer(&headers), Some("abc"));
        headers.insert(AUTHORIZATION, HeaderValue::from_static("bearer abc"));
        assert_eq!(bearer(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Basic abc"));
        assert_eq!(bearer(&headers), None);
    }

    // pc/main/freelens-proxy/get-cluster-for-request.test.ts, the loopback case

    #[test]
    fn the_cluster_is_the_first_segment_and_the_rest_goes_to_the_api() {
        assert_eq!(
            split_cluster("/some-cluster-id/api/v1/pods"),
            Some(("some-cluster-id", "/api/v1/pods"))
        );
        assert_eq!(
            split_cluster("/some-cluster-id"),
            Some(("some-cluster-id", "/"))
        );
        assert_eq!(
            split_cluster("/some-cluster-id/"),
            Some(("some-cluster-id", "/"))
        );
        assert_eq!(split_cluster("/"), None);
        assert_eq!(split_cluster(""), None);
    }

    // pc/main/freelens-proxy/allowed-request.test.ts, the loopback cases

    #[test]
    fn only_the_loopback_address_is_an_allowed_host() {
        assert!(allowed_host(Some("127.0.0.1")));
        assert!(allowed_host(Some("127.0.0.1:54321")));
        assert!(!allowed_host(Some("127.0.0.1:")));
        assert!(!allowed_host(Some("127.0.0.1:port")));
        assert!(!allowed_host(Some("127.0.0.10")));
        assert!(!allowed_host(Some("localhost:54321")));
        assert!(!allowed_host(Some("evil.example:54321")));
        assert!(!allowed_host(None));
    }

    #[test]
    fn an_upgrade_is_told_by_its_upgrade_or_connection_header() {
        let mut headers = HeaderMap::new();
        assert!(!is_upgrade(&headers));
        headers.insert(CONNECTION, HeaderValue::from_static("keep-alive, Upgrade"));
        assert!(is_upgrade(&headers));
        let mut headers = HeaderMap::new();
        headers.insert(UPGRADE, HeaderValue::from_static("SPDY/3.1"));
        assert!(is_upgrade(&headers));
    }

    #[test]
    fn the_certificate_is_a_pem_certificate_authority() {
        let certificate = make_certificate().unwrap();
        assert!(certificate.pem.starts_with("-----BEGIN CERTIFICATE-----"));
    }
}
