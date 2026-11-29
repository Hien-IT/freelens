/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! One port forward's kubectl (`specs/012-main-port-forward`, research R3,
//! R4 and R7): starting it, reading the local port it reports, waiting until
//! that port answers, and the check that a local port is free.

use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

use crate::foundation::shell_env::Env;

/// The limits of a start (data-model.md "Timing"), the Electron build's by
/// default: `getPortFromStream`'s 15 s for the report, and
/// `waitUntilUsedOnHost`'s 15 s, tried every 500 ms, for the port.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub report: Duration,
    pub listen: Duration,
    pub retry: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            report: Duration::from_secs(15),
            listen: Duration::from_secs(15),
            retry: Duration::from_millis(500),
        }
    }
}

/// A kubectl that forwards: its process, which the caller reaps, and the
/// local port it listens on.
pub struct Started {
    pub child: Child,
    pub pid: u32,
    pub local_port: u16,
}

/// The local port of kubectl's report, `Forwarding from <address> -> <port>`,
/// matched as `getPortFromStream` matches `^forwarding from (?<address>.+) ->`
/// case-insensitively; the port is the part after the last `:` of the
/// address, as `new URL("s://" + address)` reads it.
pub fn reported_port(line: &str) -> Option<u16> {
    const PREFIX: &str = "forwarding from ";
    let head = line.get(..PREFIX.len())?;
    if !head.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let rest = &line[PREFIX.len()..];
    let address = &rest[..rest.rfind(" ->")?];
    let (_, port) = address.trim().rsplit_once(':')?;
    port.parse().ok()
}

/// Runs `kubectl` with `args` and `env` and waits until it forwards: until it
/// reports its local port and that port accepts a connection on `address`,
/// within `timing`. On any failure kubectl is killed and reaped.
pub async fn start(
    kubectl: &Path,
    args: &[String],
    env: &Env,
    address: &str,
    timing: Timing,
) -> Result<Started, String> {
    let mut child = Command::new(kubectl)
        .args(args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run {}: {error}", kubectl.display()))?;
    let pid = child.id().unwrap_or_default();
    // Both pipes are read until kubectl ends: it writes a line for each
    // connection, and a pipe nobody reads would stop it once full.
    tokio::spawn(drain(child.stderr.take().expect("a piped stderr")));
    let mut stdout = BufReader::new(child.stdout.take().expect("a piped stdout"));
    let reported = tokio::time::timeout(timing.report, async {
        let mut line = Vec::new();
        loop {
            line.clear();
            match stdout.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => return None,
                Ok(_) => {
                    if let Some(port) = reported_port(String::from_utf8_lossy(&line).trim_end()) {
                        return Some(port);
                    }
                }
            }
        }
    })
    .await;
    let local_port = match reported {
        Ok(Some(port)) => port,
        Ok(None) => return Err(end(child, "kubectl ended before it reported a port").await),
        Err(_) => return Err(end(child, "kubectl did not report a port in time").await),
    };
    tokio::spawn(drain(stdout));
    // A kubectl that ends while its port is awaited fails the start at once,
    // where the Electron build waits for its limit.
    let used = tokio::select! {
        used = wait_until_used(address, local_port, timing) => used,
        _ = child.wait() => Err("kubectl ended before its port answered".into()),
    };
    if let Err(error) = used {
        return Err(end(child, &error).await);
    }
    Ok(Started {
        child,
        pid,
        local_port,
    })
}

async fn drain(stream: impl AsyncRead + Unpin) {
    let mut stream = stream;
    let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
}

/// Kills and reaps a kubectl that did not start forwarding.
async fn end(mut child: Child, reason: &str) -> String {
    let _ = child.start_kill();
    let _ = child.wait().await;
    reason.to_string()
}

/// `waitUntilUsedOnHost`: a connection to `port` on `host`, tried every
/// `retry` until one succeeds; a refused one is tried again, any other error
/// ends the wait, and so does `listen`.
pub async fn wait_until_used(host: &str, port: u16, timing: Timing) -> Result<(), String> {
    let waited = tokio::time::timeout(timing.listen, async {
        loop {
            match TcpStream::connect((host, port)).await {
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == ErrorKind::ConnectionRefused => {}
                Err(error) => return Err(error.to_string()),
            }
            tokio::time::sleep(timing.retry).await;
        }
    })
    .await;
    waited.unwrap_or_else(|_| Err("timeout".into()))
}

/// `waitUntilFree(port, 200, 1000)` of `tcp-port-used`: answers once a
/// connection to `127.0.0.1:<port>` is refused, tried at once and every
/// 200 ms; any other error fails, and so does `timeout` after 1 s.
pub async fn wait_until_free(port: u16) -> Result<(), String> {
    let waited = tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            match TcpStream::connect(("127.0.0.1", port)).await {
                Ok(connection) => drop(connection),
                Err(error) if error.kind() == ErrorKind::ConnectionRefused => return Ok(()),
                Err(error) => return Err(error.to_string()),
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    waited.unwrap_or_else(|_| Err("timeout".into()))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tokio::net::TcpListener;

    use super::*;

    fn short() -> Timing {
        Timing {
            report: Duration::from_millis(600),
            listen: Duration::from_millis(600),
            retry: Duration::from_millis(50),
        }
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn the_report_line_names_the_local_port() {
        assert_eq!(
            reported_port("Forwarding from 127.0.0.1:8080 -> 80"),
            Some(8080)
        );
        assert_eq!(
            reported_port("Forwarding from [::1]:8080 -> 80"),
            Some(8080)
        );
        assert_eq!(
            reported_port("FORWARDING FROM 127.0.0.1:8080 -> 80"),
            Some(8080)
        );
        assert_eq!(reported_port("Handling connection for 8080"), None);
        assert_eq!(
            reported_port("E: Forwarding from 127.0.0.1:8080 -> 80"),
            None
        );
        assert_eq!(reported_port("Forwarding from 127.0.0.1:8080"), None);
        assert_eq!(reported_port("Forwarding from"), None);
    }

    #[tokio::test]
    async fn the_port_is_used_once_it_accepts_a_connection() {
        let port = free_port();
        let binding = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
            let _ = listener.accept().await;
        });
        assert_eq!(wait_until_used("127.0.0.1", port, short()).await, Ok(()));
        binding.abort();
    }

    #[tokio::test]
    async fn the_wait_for_a_port_that_never_answers_ends_at_its_limit() {
        let started = Instant::now();
        let waited = wait_until_used("127.0.0.1", free_port(), short()).await;
        assert_eq!(waited, Err("timeout".into()));
        assert!(started.elapsed() >= Duration::from_millis(550));
    }

    #[tokio::test]
    async fn an_address_that_cannot_be_resolved_fails_at_once() {
        let started = Instant::now();
        let waited = wait_until_used("no-such-host.invalid", 8080, short()).await;
        assert!(waited.is_err_and(|error| error != "timeout"));
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[tokio::test]
    async fn a_kubectl_that_ends_before_its_report_fails_at_once() {
        let started = Instant::now();
        let timing = Timing {
            report: Duration::from_secs(5),
            ..short()
        };
        let failed = start(
            Path::new("/usr/bin/true"),
            &[],
            &Env::new(),
            "localhost",
            timing,
        )
        .await;
        assert_eq!(
            failed.err().as_deref(),
            Some("kubectl ended before it reported a port")
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn a_kubectl_that_cannot_run_fails() {
        let failed = start(
            Path::new("/no/such/kubectl"),
            &[],
            &Env::new(),
            "localhost",
            short(),
        )
        .await;
        assert!(failed.is_err_and(|error| error.starts_with("cannot run /no/such/kubectl")));
    }

    #[tokio::test]
    async fn a_free_port_answers_at_once() {
        let started = Instant::now();
        assert_eq!(wait_until_free(free_port()).await, Ok(()));
        assert!(started.elapsed() < Duration::from_millis(150));
    }

    #[tokio::test]
    async fn a_port_answers_once_its_listener_closes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let closing = tokio::spawn(async move {
            let deadline = tokio::time::sleep(Duration::from_millis(300));
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    _ = &mut deadline => break,
                    _ = listener.accept() => {}
                }
            }
        });
        let started = Instant::now();
        assert_eq!(wait_until_free(port).await, Ok(()));
        assert!(started.elapsed() >= Duration::from_millis(250));
        closing.await.unwrap();
    }

    #[tokio::test]
    async fn a_port_that_keeps_listening_fails_with_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepting = tokio::spawn(async move {
            loop {
                let _ = listener.accept().await;
            }
        });
        let started = Instant::now();
        assert_eq!(wait_until_free(port).await, Err("timeout".into()));
        assert!(started.elapsed() >= Duration::from_millis(800));
        accepting.abort();
    }
}
