/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! A terminal's status lines (`specs/005-terminal-pty`, research R10), ported
//! from `main/shell-session/send-terminal-status.ts`: one line each, cut to 500
//! characters, and the kubectl preparation's phases, download progress at
//! most every 200 ms, and problems.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::kube_tools::kubectl::Progress;

const MAX_LENGTH: usize = 500;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Error,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Error => "error",
        }
    }
}

/// Sends one status line of a terminal.
pub type Send = Arc<dyn Fn(Level, String) + std::marker::Send + Sync>;

/// The status lines of one terminal.
#[derive(Clone)]
pub struct Reporter {
    send: Send,
}

impl Reporter {
    pub fn new(send: Send) -> Self {
        Self { send }
    }

    pub fn info(&self, message: &str) {
        (self.send)(Level::Info, single_line(message));
    }

    pub fn error(&self, message: &str) {
        (self.send)(Level::Error, single_line(message));
    }
}

/// What would break onto another line collapsed to a space; runs of spaces
/// kept, as the download line aligns itself with them; cut with `...`.
pub fn single_line(message: &str) -> String {
    let mut collapsed = String::with_capacity(message.len());
    let mut in_break = false;
    for character in message.chars() {
        if matches!(character, '\r' | '\n' | '\t' | '\u{b}' | '\u{c}') {
            if !in_break {
                collapsed.push(' ');
            }
            in_break = true;
        } else {
            collapsed.push(character);
            in_break = false;
        }
    }
    let trimmed = collapsed.trim();
    if trimmed.chars().count() > MAX_LENGTH {
        let kept: String = trimmed.chars().take(MAX_LENGTH - 3).collect();
        format!("{kept}...")
    } else {
        trimmed.to_string()
    }
}

/// `bytesToUnits` of `@freelensapp/utilities` with one decimal, or `0.0B`.
pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0.0B".into();
    }
    const SUFFIXES: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let index = ((bytes as f64).ln() / 1024f64.ln()).floor() as usize;
    let index = index.min(SUFFIXES.len() - 1);
    let magnitude = 1024f64.powi(index as i32);
    format!("{:.1}{}", bytes as f64 / magnitude, SUFFIXES[index])
}

/// The download line, its percentage of fixed width so the line does not jitter.
pub fn download_line(version: &str, transferred: u64, total: Option<u64>) -> String {
    let (percentage, out_of) = match total.filter(|total| *total > 0) {
        Some(total) => (
            format!("{:>3}%  ", transferred * 100 / total),
            format!(" / {}", format_bytes(total)),
        ),
        None => (String::new(), String::new()),
    };
    format!(
        "Downloading kubectl v{version}  {percentage}{}{out_of}",
        format_bytes(transferred)
    )
}

struct Throttle {
    last: Option<Instant>,
    pending: Option<(u64, Option<u64>)>,
    scheduled: bool,
}

/// The kubectl preparation's reports as status lines, and a `done` that drops
/// a progress line not sent yet, so it cannot land on top of what follows.
pub struct KubectlStatus {
    pub progress: Progress,
    generation: Arc<AtomicU64>,
    throttle: Arc<Mutex<Throttle>>,
}

impl KubectlStatus {
    /// Must be called on a tokio runtime: a trailing progress line is sent
    /// from a timer, as `throttle` of es-toolkit sends it.
    pub fn new(version: &str, reporter: &Reporter) -> Self {
        let generation = Arc::new(AtomicU64::new(0));
        let throttle = Arc::new(Mutex::new(Throttle {
            last: None,
            pending: None,
            scheduled: false,
        }));
        let send_progress = {
            let reporter = reporter.clone();
            let version = version.to_string();
            move |transferred: u64, total: Option<u64>| {
                reporter.info(&download_line(&version, transferred, total));
            }
        };
        let on_download = {
            let throttle = Arc::clone(&throttle);
            let generation = Arc::clone(&generation);
            let send_progress = send_progress.clone();
            Arc::new(move |transferred: u64, total: Option<u64>| {
                let now = Instant::now();
                let mut state = throttle.lock().expect("the throttle lock");
                let due = state
                    .last
                    .is_none_or(|last| now.duration_since(last) >= PROGRESS_INTERVAL);
                if due && !state.scheduled {
                    state.last = Some(now);
                    state.pending = None;
                    drop(state);
                    send_progress(transferred, total);
                    return;
                }
                state.pending = Some((transferred, total));
                if state.scheduled {
                    return;
                }
                state.scheduled = true;
                let wait =
                    PROGRESS_INTERVAL.saturating_sub(now.duration_since(state.last.unwrap_or(now)));
                drop(state);
                let throttle = Arc::clone(&throttle);
                let generation = Arc::clone(&generation);
                let scheduled_in = generation.load(Ordering::SeqCst);
                let send_progress = send_progress.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    let pending = {
                        let mut state = throttle.lock().expect("the throttle lock");
                        state.scheduled = false;
                        if generation.load(Ordering::SeqCst) != scheduled_in {
                            return;
                        }
                        state.last = Some(Instant::now());
                        state.pending.take()
                    };
                    if let Some((transferred, total)) = pending {
                        send_progress(transferred, total);
                    }
                });
            })
        };
        let cancel = {
            let throttle = Arc::clone(&throttle);
            let generation = Arc::clone(&generation);
            move || {
                generation.fetch_add(1, Ordering::SeqCst);
                throttle.lock().expect("the throttle lock").pending = None;
            }
        };
        let on_phase = {
            let reporter = reporter.clone();
            let cancel = cancel.clone();
            Arc::new(move |message: &str| {
                cancel();
                reporter.info(message);
            })
        };
        let on_problem = {
            let reporter = reporter.clone();
            Arc::new(move |message: &str| reporter.error(message))
        };
        Self {
            progress: Progress {
                on_phase: Some(on_phase),
                on_download: Some(on_download),
                on_problem: Some(on_problem),
            },
            generation,
            throttle,
        }
    }

    /// Drops a progress line not sent yet.
    pub fn done(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.throttle.lock().expect("the throttle lock").pending = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // pc/main/shell-session/send-terminal-status.test.ts

    type Sent = Arc<Mutex<Vec<(Level, String)>>>;

    fn reporter() -> (Reporter, Sent) {
        let sent: Sent = Arc::default();
        let sink = Arc::clone(&sent);
        (
            Reporter::new(Arc::new(move |level, message| {
                sink.lock().unwrap().push((level, message));
            })),
            sent,
        )
    }

    fn messages(sent: &Sent) -> Vec<String> {
        sent.lock()
            .unwrap()
            .iter()
            .map(|(_, message)| message.clone())
            .collect()
    }

    #[test]
    fn info_and_error_lines() {
        let (reporter, sent) = reporter();
        reporter.info("Starting shell ...");
        reporter.error("Failed");
        assert_eq!(
            *sent.lock().unwrap(),
            [
                (Level::Info, "Starting shell ...".to_string()),
                (Level::Error, "Failed".to_string())
            ]
        );
    }

    #[test]
    fn a_multi_line_message_is_collapsed() {
        assert_eq!(single_line("a\nb\r\n\tc  d\n"), "a b c  d");
    }

    #[test]
    fn a_long_message_is_cut_with_an_ellipsis() {
        let line = single_line(&"x".repeat(600));
        assert_eq!(line.chars().count(), 500);
        assert!(line.ends_with("x..."));
        assert_eq!(single_line(&"x".repeat(500)).len(), 500);
    }

    #[test]
    fn the_download_line_has_a_percentage_and_both_sizes() {
        assert_eq!(
            download_line("1.33.4", 28_732_620, Some(61_970_432)),
            "Downloading kubectl v1.33.4   46%  27.4MiB / 59.1MiB"
        );
        assert_eq!(
            download_line("1.33.4", 0, Some(61_970_432)),
            "Downloading kubectl v1.33.4    0%  0.0B / 59.1MiB"
        );
        assert_eq!(
            download_line("1.33.4", 28_732_620, None),
            "Downloading kubectl v1.33.4  27.4MiB"
        );
        assert_eq!(
            download_line("1.33.4", 100, Some(61_970_432)),
            "Downloading kubectl v1.33.4    0%  100.0B / 59.1MiB"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_progress_is_sent_at_most_every_200_ms() {
        let (reporter, sent) = reporter();
        let status = KubectlStatus::new("1.33.4", &reporter);
        let on_download = status.progress.on_download.clone().unwrap();
        for transferred in (0..1000).step_by(100) {
            on_download(transferred, Some(61_970_432));
        }
        assert_eq!(messages(&sent).len(), 1);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            messages(&sent),
            [
                "Downloading kubectl v1.33.4    0%  0.0B / 59.1MiB",
                "Downloading kubectl v1.33.4    0%  900.0B / 59.1MiB"
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn done_drops_a_progress_line_not_sent_yet() {
        let (reporter, sent) = reporter();
        let status = KubectlStatus::new("1.33.4", &reporter);
        let on_download = status.progress.on_download.clone().unwrap();
        on_download(100, Some(61_970_432));
        on_download(200, Some(61_970_432));
        status.done();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(messages(&sent).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_phase_is_the_last_line_with_no_progress_after_it() {
        let (reporter, sent) = reporter();
        let status = KubectlStatus::new("1.33.4", &reporter);
        let progress = status.progress.clone();
        (progress.on_download.as_ref().unwrap())(100, Some(61_970_432));
        (progress.on_download.as_ref().unwrap())(61_970_432, Some(61_970_432));
        (progress.on_phase.as_ref().unwrap())("Verifying kubectl v1.33.4 ...");
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            messages(&sent),
            [
                "Downloading kubectl v1.33.4    0%  100.0B / 59.1MiB",
                "Verifying kubectl v1.33.4 ..."
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_download_line_follows_the_download_phase() {
        let (reporter, sent) = reporter();
        let status = KubectlStatus::new("1.33.4", &reporter);
        let progress = status.progress.clone();
        (progress.on_phase.as_ref().unwrap())("Downloading kubectl v1.33.4 ...");
        (progress.on_download.as_ref().unwrap())(0, Some(61_970_432));
        tokio::time::sleep(Duration::from_secs(1)).await;
        (progress.on_download.as_ref().unwrap())(28_732_620, Some(61_970_432));
        assert_eq!(
            messages(&sent),
            [
                "Downloading kubectl v1.33.4 ...",
                "Downloading kubectl v1.33.4    0%  0.0B / 59.1MiB",
                "Downloading kubectl v1.33.4   46%  27.4MiB / 59.1MiB"
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_problem_is_an_error_line() {
        let (reporter, sent) = reporter();
        let status = KubectlStatus::new("1.33.4", &reporter);
        (status.progress.on_problem.as_ref().unwrap())(
            "Failed to download kubectl v1.33.4 (boom) - using the bundled v1.37.2",
        );
        assert_eq!(sent.lock().unwrap()[0].0, Level::Error);
    }
}
