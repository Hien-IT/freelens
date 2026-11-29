/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! A terminal's shell in a pty (`specs/005-terminal-pty`, research R1, R3 and
//! R4): one blocking reader thread that decodes UTF-8 and pauses while too much
//! output waits for the view, one writer thread, and the master for resizes.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};

use crate::foundation::shell_env::Env;

/// The size a terminal starts with until its view gives one, as node-pty's
/// spawn in the Electron build (`shell-session.ts`).
pub const INITIAL_COLS: u16 = 80;
pub const INITIAL_ROWS: u16 = 30;
/// Above this many bytes of output waiting for the view, the pty is not read.
pub const PAUSE_ABOVE: usize = 1024 * 1024;
const PAUSE_CHECK: Duration = Duration::from_millis(20);
const READ_SIZE: usize = 64 * 1024;
/// How long an exit waits for the reader to drain the pty.
const DRAIN: Duration = Duration::from_millis(200);

/// What to start.
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    pub env: Env,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
}

/// What the session calls back.
pub struct Hooks {
    /// Each decoded piece of output, in order, on the reader thread.
    pub output: Box<dyn FnMut(String) + Send>,
    /// The bytes of output that wait for the view now.
    pub waiting: Box<dyn Fn() -> usize + Send>,
    /// The exit code, once, after the output read so far.
    pub exited: Box<dyn FnOnce(u32) + Send>,
}

/// A running shell.
pub struct Session {
    master: Mutex<Box<dyn MasterPty + Send>>,
    input: mpsc::Sender<Vec<u8>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
    /// Set once the shell has ended and been reaped, when its pid may belong
    /// to another process.
    exited: Arc<AtomicBool>,
    last_output: Arc<Mutex<String>>,
}

impl Session {
    pub fn spawn(spawn: Spawn, hooks: Hooks) -> Result<Self, String> {
        let pty = NativePtySystem::default();
        let pair = pty
            .openpty(size(spawn.cols, spawn.rows))
            .map_err(|error| error.to_string())?;
        let mut command = CommandBuilder::new(&spawn.program);
        command.args(&spawn.args);
        command.cwd(&spawn.cwd);
        command.env_clear();
        for (name, value) in &spawn.env {
            command.env(name, value);
        }
        // node-pty sets `PWD` to the directory it is given, so that the shell
        // keeps that path rather than its resolved one (`unixTerminal.js`).
        command.env("PWD", &spawn.cwd);
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| error.to_string())?;
        drop(pair.slave);
        let pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| error.to_string())?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|error| error.to_string())?;

        let last_output = Arc::new(Mutex::new(String::new()));
        let exited = Arc::new(AtomicBool::new(false));
        let (drained_tx, drained_rx) = mpsc::channel::<()>();
        let Hooks {
            mut output,
            waiting,
            exited: on_exit,
        } = hooks;

        let keeping = Arc::clone(&last_output);
        let ended = Arc::clone(&exited);
        let reaped = Arc::clone(&exited);
        std::thread::spawn(move || {
            let mut decoder = Utf8Decoder::default();
            let mut buffer = vec![0u8; READ_SIZE];
            loop {
                while waiting() > PAUSE_ABOVE && !ended.load(Ordering::SeqCst) {
                    std::thread::sleep(PAUSE_CHECK);
                }
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        let text = decoder.decode(&buffer[..read]);
                        if !text.is_empty() {
                            text.clone_into(&mut keeping.lock().expect("the output lock"));
                            output(text);
                        }
                    }
                }
            }
            let _ = drained_tx.send(());
        });

        let (input, inputs) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for data in inputs {
                if writer
                    .write_all(&data)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });

        std::thread::spawn(move || {
            let code = child.wait().map_or(1, |status| status.exit_code());
            reaped.store(true, Ordering::SeqCst);
            let _ = drained_rx.recv_timeout(DRAIN);
            on_exit(code);
        });

        Ok(Self {
            master: Mutex::new(pair.master),
            input,
            killer: Mutex::new(killer),
            pid,
            exited,
            last_output,
        })
    }

    /// Writes to the shell, in order, without blocking the caller.
    pub fn write(&self, data: &str) {
        let _ = self.input.send(data.as_bytes().to_vec());
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self
            .master
            .lock()
            .expect("the pty lock")
            .resize(size(cols, rows));
    }

    /// Ends the shell with `SIGHUP`, as node-pty's `kill()` does.
    pub fn kill(&self) {
        let _ = self.killer.lock().expect("the killer lock").kill();
    }

    /// Ends the shell as the Electron build's quit does: `SIGTERM`, which its
    /// clean-up sends, then `SIGHUP`, which the close of the pty at the end of
    /// its process sends (research R12). An interactive shell ignores
    /// `SIGTERM`, and the core's pty stays open while the shell runs, so the
    /// hangup is sent here.
    pub fn stop(&self) {
        self.signal(libc::SIGTERM, false);
        self.signal(libc::SIGHUP, false);
    }

    /// Kills the shell's process group with `SIGKILL`: what a [`stop`] left
    /// running, such as a program that ignores both signals, or the program
    /// an interactive shell runs with `exec` right after the signals reached
    /// the shell, which they did not end (research R12).
    ///
    /// [`stop`]: Self::stop
    pub fn kill_group(&self) {
        // The shell is a session leader (portable-pty calls `setsid`), so its
        // pid is its process group's id, whatever it ran with `exec`.
        self.signal(libc::SIGKILL, true);
    }

    /// Whether the shell has ended and been reaped.
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Sends `signal` to the shell, or to its process group, unless the shell
    /// has been reaped, after which its pid may be another process's.
    fn signal(&self, signal: libc::c_int, group: bool) {
        if self.has_exited() {
            return;
        }
        if let Some(pid) = self.pid.and_then(|pid| i32::try_from(pid).ok()) {
            let target = if group { -pid } else { pid };
            // SAFETY: a plain system call on a process the core started.
            unsafe {
                libc::kill(target, signal);
            }
        }
    }

    /// The text of the last read, as the Electron build's `lastOutputs` keeps it.
    pub fn last_output(&self) -> String {
        self.last_output.lock().expect("the output lock").clone()
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// UTF-8 across reads: the bytes of a character cut by a read wait for the
/// next one; invalid bytes become U+FFFD.
#[derive(Default)]
pub struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        let mut input = std::mem::take(&mut self.pending);
        input.extend_from_slice(bytes);
        let mut text = String::new();
        let mut rest = &input[..];
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    text.push_str(std::str::from_utf8(valid).expect("checked as valid"));
                    match error.error_len() {
                        Some(invalid) => {
                            text.push('\u{FFFD}');
                            rest = &after[invalid..];
                        }
                        None => {
                            self.pending = after.to_vec();
                            break;
                        }
                    }
                }
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_character_cut_across_reads_is_decoded_whole() {
        for character in ["é", "€", "😀"] {
            let bytes = format!("a{character}b").into_bytes();
            for cut in 1..bytes.len() {
                let mut decoder = Utf8Decoder::default();
                let text = decoder.decode(&bytes[..cut]) + &decoder.decode(&bytes[cut..]);
                assert_eq!(text, format!("a{character}b"), "{character} cut at {cut}");
            }
        }
    }

    #[test]
    fn invalid_bytes_become_the_replacement_character() {
        let mut decoder = Utf8Decoder::default();
        assert_eq!(decoder.decode(b"a\xffb"), "a\u{FFFD}b");
        assert_eq!(decoder.decode(b"\xc3"), "");
        assert_eq!(decoder.decode(b"x"), "\u{FFFD}x");
    }

    struct Run {
        session: Session,
        output: mpsc::Receiver<String>,
        exit: mpsc::Receiver<u32>,
        waiting: Arc<AtomicUsize>,
    }

    fn run(program: &str, args: &[&str]) -> Run {
        let (out_tx, output) = mpsc::channel();
        let (exit_tx, exit) = mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let measured = Arc::clone(&waiting);
        let env: Env = HashMap::from([
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("PS1".to_string(), "$ ".to_string()),
            (
                "HOME".to_string(),
                std::env::temp_dir().display().to_string(),
            ),
        ]);
        let session = Session::spawn(
            Spawn {
                program: program.into(),
                args: args.iter().map(|arg| arg.to_string()).collect(),
                env,
                cwd: std::env::temp_dir(),
                cols: INITIAL_COLS,
                rows: INITIAL_ROWS,
            },
            Hooks {
                output: Box::new(move |text| {
                    let _ = out_tx.send(text);
                }),
                waiting: Box::new(move || measured.load(Ordering::SeqCst)),
                exited: Box::new(move |code| {
                    let _ = exit_tx.send(code);
                }),
            },
        )
        .unwrap();
        Run {
            session,
            output,
            exit,
            waiting,
        }
    }

    /// The output until `needle` shows, at most 5 s.
    fn until(output: &mpsc::Receiver<String>, needle: &str) -> String {
        let started = Instant::now();
        let mut seen = String::new();
        while !seen.contains(needle) {
            let left = Duration::from_secs(5).saturating_sub(started.elapsed());
            match output.recv_timeout(left) {
                Ok(text) => seen.push_str(&text),
                Err(_) => panic!("{needle:?} never came; got {seen:?}"),
            }
        }
        seen
    }

    #[test]
    fn the_shell_starts_at_80_by_30_and_follows_a_resize() {
        let run = run("/bin/sh", &[]);
        run.session.write("stty size\n");
        until(&run.output, "30 80");
        run.session.resize(120, 40);
        run.session.write("stty size\n");
        until(&run.output, "40 120");
        run.session.write("exit 3\n");
        assert_eq!(run.exit.recv_timeout(Duration::from_secs(5)).unwrap(), 3);
    }

    #[test]
    fn the_shell_keeps_the_working_directory_as_it_was_given() {
        // The temporary directory of macOS is a path through the /var link.
        let run = run("/bin/zsh", &["-f"]);
        run.session.write("printf 'D%sD\\n' \"$PWD\"\n");
        let text = until(&run.output, "D\r\n");
        assert!(
            text.contains(&format!("D{}D", std::env::temp_dir().display())),
            "{text:?}"
        );
        run.session.kill();
    }

    #[test]
    fn input_reaches_the_shell_in_order() {
        let run = run("/bin/sh", &[]);
        for n in 0..50 {
            run.session.write(&format!("echo line-{n}\n"));
        }
        let seen = until(&run.output, "line-49\r\n");
        let positions: Vec<_> = (0..50)
            .map(|n| seen.rfind(&format!("line-{n}\r\n")).unwrap())
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!run.session.last_output().is_empty());
        run.session.write("exit\n");
        assert_eq!(run.exit.recv_timeout(Duration::from_secs(5)).unwrap(), 0);
    }

    #[test]
    fn a_kill_and_a_stop_end_the_shell() {
        let killed = run("/bin/sleep", &["30"]);
        assert!(killed.session.pid().is_some());
        killed.session.kill();
        assert!(killed.exit.recv_timeout(Duration::from_secs(5)).is_ok());
        let stopped = run("/bin/sleep", &["30"]);
        stopped.session.stop();
        assert!(stopped.exit.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn a_stop_ends_an_interactive_shell_which_ignores_sigterm() {
        let run = run("/bin/sh", &[]);
        until(&run.output, "$ ");
        run.session.stop();
        assert!(run.exit.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(run.session.has_exited());
    }

    #[test]
    fn a_group_kill_ends_what_ignores_a_stop() {
        // Ignored signals stay ignored across `exec`.
        let run = run(
            "/bin/sh",
            &["-c", "trap '' TERM HUP; echo ready; exec sleep 30"],
        );
        until(&run.output, "ready");
        run.session.stop();
        assert!(run.exit.recv_timeout(Duration::from_millis(500)).is_err());
        assert!(!run.session.has_exited());
        run.session.kill_group();
        assert!(run.exit.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn the_reader_waits_while_too_much_output_waits_for_the_view() {
        let run = run("/bin/sh", &["-c", "printf '%2000000s' x; sleep 1"]);
        run.waiting.store(PAUSE_ABOVE + 1, Ordering::SeqCst);
        // The first read may have started before the pause was set.
        std::thread::sleep(Duration::from_millis(300));
        let mut early = 0;
        while let Ok(text) = run.output.try_recv() {
            early += text.len();
        }
        assert!(early <= READ_SIZE, "read {early} bytes while paused");
        std::thread::sleep(Duration::from_millis(300));
        assert!(run.output.try_recv().is_err(), "read while paused");
        run.waiting.store(0, Ordering::SeqCst);
        let mut total = early;
        let started = Instant::now();
        while total < 2_000_000 && started.elapsed() < Duration::from_secs(10) {
            if let Ok(text) = run.output.recv_timeout(Duration::from_secs(1)) {
                total += text.len();
            }
        }
        assert_eq!(total, 2_000_000);
        assert_eq!(run.exit.recv_timeout(Duration::from_secs(5)).unwrap(), 0);
    }
}
