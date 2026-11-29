/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The port forwards of the core (`specs/012-main-port-forward`): the
//! routes `/api/pods/port-forward/{namespace}/{kind}/{name}` of the cluster
//! frames (contracts/routes.md), the channel `wait-until-port-free`
//! (contracts/wait-until-port-free.md), and the end of every forward on its
//! cluster's disconnect and at quit (contracts/core-api.md).

pub mod kubectl;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt, Shared};
use http::{Method, Request, Response, StatusCode};
use serde_json::{Value, json};
use tokio::sync::Notify;

pub use self::kubectl::Timing;
use crate::cluster::Clusters;
use crate::kube_tools::KubeTools;
use crate::kube_tools::env;
use crate::messaging::{ChannelError, Channels, DuplicateChannel, Log, RequestChannel, View};
use crate::routes::{Audience, DuplicateRoute, Routes};

/// `waitUntilPortFreeChannel` of `features/port-forward/common/channel.ts`.
pub const WAIT_UNTIL_PORT_FREE: RequestChannel<Value, ()> =
    RequestChannel::new("wait-until-port-free");

const PREFIX: &str = "/api/pods/port-forward/";

/// What a forward is found by (data-model.md "Key"); the cluster is always
/// the frame's own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    cluster: String,
    kind: String,
    namespace: String,
    name: String,
    port: u16,
}

/// A forward that runs (data-model.md "Slot", Running).
struct Forward {
    local_port: u16,
    pid: u32,
    /// Set by the reaper under the map's lock once kubectl has ended, so
    /// that a process id is never signalled after it was reaped.
    ended: AtomicBool,
    /// Wakes the reaper, which owns the process, to end it.
    stop: Notify,
}

/// Why a start failed, which decides the answer's message (FR-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// The start failed before kubectl ran.
    BeforeKubectl,
    /// kubectl did not start forwarding.
    NotForwarding,
}

type Start = Shared<BoxFuture<'static, Result<u16, Failure>>>;

enum Slot {
    /// The start every request of the key joins (research R5).
    Starting {
        id: u64,
        start: Start,
    },
    Running(Arc<Forward>),
}

struct Inner {
    clusters: Clusters,
    tools: KubeTools,
    log: Log,
    timing: Timing,
    slots: Mutex<HashMap<Key, Slot>>,
    next: AtomicU64,
}

/// The shared handle; cheap to clone.
#[derive(Clone)]
pub struct PortForwards {
    inner: Arc<Inner>,
}

impl PortForwards {
    pub fn new(clusters: &Clusters, tools: &KubeTools, log: Log) -> Self {
        Self::with_timing(clusters, tools, log, Timing::default())
    }

    /// `new` with other limits, for tests.
    pub fn with_timing(clusters: &Clusters, tools: &KubeTools, log: Log, timing: Timing) -> Self {
        let forwards = Self {
            inner: Arc::new(Inner {
                clusters: clusters.clone(),
                tools: tools.clone(),
                log,
                timing,
                slots: Mutex::new(HashMap::new()),
                next: AtomicU64::new(0),
            }),
        };
        // A cluster's disconnect, its removal included, ends its forwards (FR-011).
        let ending = Arc::downgrade(&forwards.inner);
        clusters.on_disconnected(move |cluster| {
            if let Some(inner) = ending.upgrade() {
                PortForwards { inner }.end_cluster(cluster);
            }
        });
        forwards
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Slot>> {
        self.inner.slots.lock().expect("the port forwards lock")
    }

    fn log(&self, line: &str) {
        (self.inner.log)(line);
    }

    /// Registers `wait-until-port-free`, for every view.
    pub fn register(&self, channels: &mut Channels) -> Result<(), DuplicateChannel> {
        channels.answer(
            WAIT_UNTIL_PORT_FREE,
            |request: Value, _view: View| async move {
                let port = request.get("port");
                match port
                    .and_then(Value::as_u64)
                    .filter(|port| (1..=65535).contains(port))
                {
                    Some(port) => kubectl::wait_until_free(port as u16)
                        .await
                        .map_err(ChannelError::from),
                    // As `${port}` writes it: a string without its quotes.
                    None => Err(ChannelError::from(format!(
                        "\"{}\" is not a port",
                        match port {
                            None => "undefined".to_string(),
                            Some(Value::String(text)) => text.clone(),
                            Some(other) => other.to_string(),
                        }
                    ))),
                }
            },
        )
    }

    /// `GET`, `POST` and `DELETE /api/pods/port-forward/`, for the cluster
    /// frames.
    pub fn register_routes(&self, routes: &mut Routes) -> Result<(), DuplicateRoute> {
        for method in [Method::GET, Method::POST, Method::DELETE] {
            let forwards = self.clone();
            routes.add(
                method,
                PREFIX,
                Audience::Clusters,
                move |request, view, _| {
                    let forwards = forwards.clone();
                    Box::pin(async move { forwards.handle(request, view).await })
                },
            )?;
        }
        Ok(())
    }

    async fn handle(&self, request: Request<Vec<u8>>, view: View) -> Response<Vec<u8>> {
        let View::Cluster(cluster) = view else {
            return empty(StatusCode::NOT_FOUND);
        };
        let Some([namespace, kind, name]) = segments(&request.uri().path()[PREFIX.len()..]) else {
            return empty(StatusCode::NOT_FOUND);
        };
        let query = request.uri().query().unwrap_or_default();
        let port = js_number(query_value(query, "port").as_deref());
        let forward_port = js_number(query_value(query, "forwardPort").as_deref());
        let key = port_of(port).map(|port| Key {
            cluster,
            kind,
            namespace,
            name,
            port,
        });
        match *request.method() {
            Method::GET => {
                let local_port = key.and_then(|key| self.running(&key)).map(|f| f.local_port);
                answer(json!({ "port": local_port }))
            }
            Method::DELETE => {
                if let Some(forward) = key.and_then(|key| self.running(&key)) {
                    forward.stop.notify_one();
                }
                answer(json!({ "status": true }))
            }
            _ => {
                let address = query_value(query, "address").map_or_else(
                    || "localhost".to_string(),
                    |address| address.chars().filter(|c| !c.is_whitespace()).collect(),
                );
                self.post(key, port, forward_port, address).await
            }
        }
    }

    fn running(&self, key: &Key) -> Option<Arc<Forward>> {
        match self.slots().get(key) {
            Some(Slot::Running(forward)) => Some(Arc::clone(forward)),
            _ => None,
        }
    }

    /// Starts a forward of the key, or answers the one that runs or starts
    /// (FR-001 to FR-006).
    async fn post(
        &self,
        key: Option<Key>,
        port: f64,
        forward_port: f64,
        address: String,
    ) -> Response<Vec<u8>> {
        let asked = port_of(forward_port).unwrap_or(0);
        let refused = match &key {
            None => Some(format!("\"{}\" is not a port", js_text(port))),
            Some(key) => [&key.namespace, &key.kind, &key.name]
                .into_iter()
                .find(|value| value.is_empty() || value.starts_with('-'))
                .map(|value| format!("\"{value}\" is not a resource")),
        };
        let started = match (key, refused) {
            (Some(key), None) => self.start(key, asked, address).await,
            (key, reason) => {
                self.log(&format!(
                    "[PORT-FORWARD-ROUTE]: failed to open a port-forward: {} {}",
                    reason.unwrap_or_default(),
                    meta(key.as_ref(), port)
                ));
                Err(Failure::BeforeKubectl)
            }
        };
        let port = js_text(port);
        match started {
            Ok(local_port) => answer(json!({ "port": local_port })),
            Err(Failure::NotForwarding) => {
                let to = if asked == 0 {
                    "random port".to_string()
                } else {
                    js_text(forward_port)
                };
                refuse(&format!("Failed to forward port {port} to {to}"))
            }
            Err(Failure::BeforeKubectl) => refuse(&format!("Failed to forward port {port}")),
        }
    }

    async fn start(&self, key: Key, asked: u16, address: String) -> Result<u16, Failure> {
        let start = {
            let mut slots = self.slots();
            match slots.get(&key) {
                Some(Slot::Running(forward)) => return Ok(forward.local_port),
                Some(Slot::Starting { start, .. }) => start.clone(),
                None => {
                    let id = self.inner.next.fetch_add(1, Ordering::SeqCst);
                    // Spawned, so that the start outlives the requests that
                    // wait for it (research R5).
                    let task = tokio::spawn(self.clone().begin(id, key.clone(), asked, address));
                    let start = async move { task.await.unwrap_or(Err(Failure::NotForwarding)) }
                        .boxed()
                        .shared();
                    slots.insert(
                        key,
                        Slot::Starting {
                            id,
                            start: start.clone(),
                        },
                    );
                    start
                }
            }
        };
        start.await
    }

    /// The start of a new forward, whose slot `id` holds until it ends.
    async fn begin(self, id: u64, key: Key, asked: u16, address: String) -> Result<u16, Failure> {
        let Key {
            cluster,
            kind,
            namespace,
            name,
            port,
        } = &key;
        self.log(&format!(
            "Creating a new port-forward {namespace}/{kind}/{name}:{port}"
        ));
        let access = match self.inner.tools.proxy_kubeconfig(cluster).await {
            Ok(access) => access,
            Err(error) => {
                self.log(&format!(
                    "[PORT-FORWARD-ROUTE]: failed to open a port-forward: {error} {}",
                    meta(Some(&key), f64::from(*port))
                ));
                self.forget_start(&key, id);
                return Err(Failure::BeforeKubectl);
            }
        };
        let shell = self.inner.clusters.shell().vars().await;
        let env = env::with_access(&shell, &access.cache, self.inner.tools.access().secret());
        let args: Vec<String> = vec![
            "--kubeconfig".into(),
            access.kubeconfig.to_string_lossy().into_owned(),
            "--cache-dir".into(),
            access.cache.to_string_lossy().into_owned(),
            "port-forward".into(),
            "--address".into(),
            address.clone(),
            "-n".into(),
            namespace.clone(),
            format!("{kind}/{name}"),
            format!("{asked}:{port}"),
        ];
        let first = address.split(',').next().unwrap_or_default();
        let started = kubectl::start(
            self.inner.tools.bundled_kubectl(),
            &args,
            &env,
            first,
            self.inner.timing,
        )
        .await;
        let Ok(started) = started else {
            self.log(&format!(
                "[PORT-FORWARD-ROUTE]: failed to start a port-forward {}",
                meta(Some(&key), f64::from(*port))
            ));
            self.forget_start(&key, id);
            return Err(Failure::NotForwarding);
        };
        let kubectl::Started {
            mut child,
            pid,
            local_port,
        } = started;
        let forward = Arc::new(Forward {
            local_port,
            pid,
            ended: AtomicBool::new(false),
            stop: Notify::new(),
        });
        let kept = {
            let mut slots = self.slots();
            let kept = matches!(slots.get(&key), Some(Slot::Starting { id: current, .. }) if *current == id);
            if kept {
                slots.insert(key.clone(), Slot::Running(Arc::clone(&forward)));
            }
            kept
        };
        if !kept {
            // A disconnect or the quit took the slot while kubectl started.
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Err(Failure::NotForwarding);
        }
        // The reaper: the only owner of the process (research R6).
        let reaping = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {}
                () = forward.stop.notified() => {
                    // Not reaped yet, so the process id is still kubectl's.
                    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
                    let _ = child.wait().await;
                }
            }
            let mut slots = reaping.slots();
            forward.ended.store(true, Ordering::SeqCst);
            if matches!(slots.get(&key), Some(Slot::Running(current)) if Arc::ptr_eq(current, &forward))
            {
                slots.remove(&key);
            }
        });
        Ok(local_port)
    }

    /// Removes the slot of a start that failed, if it still holds it.
    fn forget_start(&self, key: &Key, id: u64) {
        let mut slots = self.slots();
        if matches!(slots.get(key), Some(Slot::Starting { id: current, .. }) if *current == id) {
            slots.remove(key);
        }
    }

    /// Ends the forwards of a cluster that disconnected or left the catalog,
    /// and the starts under way for it.
    pub fn end_cluster(&self, cluster: &str) {
        self.slots().retain(|key, slot| {
            if key.cluster != cluster {
                return true;
            }
            if let Slot::Running(forward) = slot {
                forward.stop.notify_one();
                return true;
            }
            false
        });
    }

    /// At quit, from the synchronous exit handler: `SIGTERM` to every
    /// forward's kubectl, since no task runs after it; the map is cleared.
    pub fn stop_all(&self) {
        for (_, slot) in self.slots().drain() {
            if let Slot::Running(forward) = slot
                && !forward.ended.load(Ordering::SeqCst)
            {
                unsafe { libc::kill(forward.pid as i32, libc::SIGTERM) };
            }
        }
    }

    /// The process ids of the running forwards, for the tests of their end.
    pub fn pids(&self) -> Vec<u32> {
        self.slots()
            .values()
            .filter_map(|slot| match slot {
                Slot::Running(forward) => Some(forward.pid),
                Slot::Starting { .. } => None,
            })
            .collect()
    }
}

/// The fields the Electron build logs with a start's failure.
fn meta(key: Option<&Key>, port: f64) -> Value {
    json!({
        "namespace": key.map(|key| key.namespace.as_str()),
        "port": port_of(port).map_or_else(|| json!(js_text(port)), |port| json!(port)),
        "resourceType": key.map(|key| key.kind.as_str()),
        "resourceName": key.map(|key| key.name.as_str()),
    })
}

/// A port as the Electron routes take one: an integer from 1 to 65535.
fn port_of(value: f64) -> Option<u16> {
    (value.fract() == 0.0 && (1.0..=65535.0).contains(&value)).then_some(value as u16)
}

/// The three segments after the prefix, each percent-decoded as UTF-8, as
/// `@hapi/call` decodes the Electron router's parameters; none for another
/// number of segments or an escape that is not valid UTF-8.
fn segments(rest: &str) -> Option<[String; 3]> {
    let parts: Vec<&str> = rest.split('/').collect();
    let [namespace, kind, name] = parts.as_slice() else {
        return None;
    };
    let decode = |part: &str| String::from_utf8(percent_decode(part, false)?).ok();
    Some([decode(namespace)?, decode(kind)?, decode(name)?])
}

/// `URLSearchParams.get`: the first value of `key`, `+` read as a space and
/// escapes decoded, an invalid one left as it is.
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let decode = |text: &str| {
            let bytes = percent_decode(text, true).unwrap_or_else(|| text.as_bytes().to_vec());
            String::from_utf8_lossy(&bytes).into_owned()
        };
        (decode(name) == key).then(|| decode(value))
    })
}

/// The bytes of `text` with its `%XX` escapes decoded, and `+` as a space when
/// `plus` is set; none when an escape is malformed.
fn percent_decode(text: &str, plus: bool) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                at += 3;
            }
            b'+' if plus => {
                out.push(b' ');
                at += 1;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    Some(out)
}

/// JavaScript's `Number(text)`, with a missing value as `Number(null)`.
fn js_number(text: Option<&str>) -> f64 {
    let Some(text) = text else {
        return 0.0;
    };
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if text.is_empty() {
        return 0.0;
    }
    let radix = |prefix: &str, radix: u32| {
        let digits = text
            .strip_prefix(prefix)
            .or_else(|| text.strip_prefix(&prefix.to_ascii_uppercase()))?;
        u64::from_str_radix(digits, radix)
            .ok()
            .map(|value| value as f64)
    };
    if let Some(value) = radix("0x", 16)
        .or_else(|| radix("0o", 8))
        .or_else(|| radix("0b", 2))
    {
        return value;
    }
    match text.strip_prefix(['+', '-']).unwrap_or(text) {
        "Infinity" => {
            return if text.starts_with('-') {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        rest if rest.starts_with(['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '.']) => {}
        _ => return f64::NAN,
    }
    if text
        .chars()
        .all(|c| c.is_ascii_digit() || "+-.eE".contains(c))
    {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

/// A number as JavaScript prints it, for the integers and the values that the
/// Electron build's messages hold.
// shortcut: exponent forms (1e21 and up, below 1e-6) print as Rust prints them; no view sends them.
fn js_text(value: f64) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{}", value as i128)
    } else {
        format!("{value}")
    }
}

fn answer(body: Value) -> Response<Vec<u8>> {
    crate::kube_tools::respond(200, "application/json", body.to_string().into_bytes())
}

fn refuse(message: &str) -> Response<Vec<u8>> {
    crate::kube_tools::respond(
        400,
        "application/json",
        json!({ "message": message }).to_string().into_bytes(),
    )
}

fn empty(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .body(Vec::new())
        .expect("a valid response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_value_is_read_as_javascript_s_number_reads_it() {
        let number = |text: Option<&str>| js_number(text);
        assert_eq!(number(Some("80")), 80.0);
        assert_eq!(number(Some(" 80 ")), 80.0);
        assert_eq!(number(Some("")), 0.0);
        assert_eq!(number(None), 0.0);
        assert_eq!(number(Some("0x50")), 80.0);
        assert_eq!(number(Some("0X50")), 80.0);
        assert_eq!(number(Some("0o120")), 80.0);
        assert_eq!(number(Some("0b1010000")), 80.0);
        assert_eq!(number(Some("1e2")), 100.0);
        assert_eq!(number(Some("80.5")), 80.5);
        assert_eq!(number(Some(".5")), 0.5);
        assert_eq!(number(Some("+80")), 80.0);
        assert_eq!(number(Some("Infinity")), f64::INFINITY);
        assert!(number(Some("abc")).is_nan());
        assert!(number(Some("inf")).is_nan());
        assert!(number(Some("NaN")).is_nan());
        assert!(number(Some("80abc")).is_nan());
        assert!(number(Some("-0x50")).is_nan());
    }

    #[test]
    fn a_number_is_printed_as_javascript_prints_it() {
        assert_eq!(js_text(80.0), "80");
        assert_eq!(js_text(0.0), "0");
        assert_eq!(js_text(80.5), "80.5");
        assert_eq!(js_text(f64::NAN), "NaN");
        assert_eq!(js_text(f64::INFINITY), "Infinity");
        assert_eq!(js_text(-3.0), "-3");
    }

    #[test]
    fn a_port_is_an_integer_from_1_to_65535() {
        assert_eq!(port_of(80.0), Some(80));
        assert_eq!(port_of(65535.0), Some(65535));
        assert_eq!(port_of(0.0), None);
        assert_eq!(port_of(65536.0), None);
        assert_eq!(port_of(80.5), None);
        assert_eq!(port_of(f64::NAN), None);
        assert_eq!(port_of(-80.0), None);
    }

    #[test]
    fn the_path_has_three_decoded_segments() {
        let strings = |values: [&str; 3]| Some(values.map(str::to_string));
        assert_eq!(segments("ns/pod/web"), strings(["ns", "pod", "web"]));
        assert_eq!(segments("a%2Db/pod/c"), strings(["a-b", "pod", "c"]));
        assert_eq!(segments("ns/pod/a%2Fb"), strings(["ns", "pod", "a/b"]));
        assert_eq!(segments("/pod/web"), strings(["", "pod", "web"]));
        assert_eq!(segments("ns/pod/a+b"), strings(["ns", "pod", "a+b"]));
        assert_eq!(segments("ns/pod/%FF"), None);
        assert_eq!(segments("ns/pod/%zz"), None);
        assert_eq!(segments("ns/pod"), None);
        assert_eq!(segments("ns/pod/web/x"), None);
    }

    #[test]
    fn the_query_is_read_as_url_search_params_reads_it() {
        let query = "port=80&forwardPort=&address=127.0.0.1,%20::1&address=other&x=a+b";
        assert_eq!(query_value(query, "port").as_deref(), Some("80"));
        assert_eq!(query_value(query, "forwardPort").as_deref(), Some(""));
        assert_eq!(
            query_value(query, "address").as_deref(),
            Some("127.0.0.1, ::1")
        );
        assert_eq!(query_value(query, "x").as_deref(), Some("a b"));
        assert_eq!(query_value(query, "missing"), None);
        assert_eq!(query_value("port=%zz", "port").as_deref(), Some("%zz"));
        assert_eq!(query_value("port", "port").as_deref(), Some(""));
    }
}
