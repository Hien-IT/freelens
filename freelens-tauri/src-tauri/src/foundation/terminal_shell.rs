/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The lookup of the terminal's shell, `look-up-terminal-shell`
//! (`specs/011-main-shell-env/contracts/terminal-shell-lookup.md`), ported
//! from `features/terminal-shell-lookup` and `findUnixShellFile` of
//! `main/shell-session/find-shell.ts`.

use std::ffi::CString;

use serde::Serialize;

use super::shell_env::{ShellEnv, shell_of};
use crate::messaging::{Channels, DuplicateChannel, RequestChannel};

/// The answer: the shell a terminal would start, and the file it would
/// start when there is one (`TerminalShellLookup`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lookup {
    pub shell: String,
    /// Absent from the JSON, not `null`, when there is no file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

pub const LOOK_UP_TERMINAL_SHELL: RequestChannel<String, Lookup> =
    RequestChannel::new("look-up-terminal-shell");

/// Node's `path.posix.join(dir, name)`: the two joined by `/` and
/// normalized, so that the answer is the Electron build's text.
pub fn posix_join(dir: &str, name: &str) -> String {
    let joined = [dir, name]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    if joined.is_empty() {
        return ".".into();
    }
    normalize(&joined)
}

/// Node's `path.posix.normalize`.
fn normalize(path: &str) -> String {
    let absolute = path.starts_with('/');
    let trailing = path.ends_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.last().is_some_and(|last| *last != "..") {
                    segments.pop();
                } else if !absolute {
                    segments.push("..");
                }
            }
            segment => segments.push(segment),
        }
    }
    let mut normalized = segments.join("/");
    if normalized.is_empty() {
        return match (absolute, trailing) {
            (true, _) => "/".into(),
            (false, true) => "./".into(),
            (false, false) => ".".into(),
        };
    }
    if trailing {
        normalized.push('/');
    }
    if absolute {
        format!("/{normalized}")
    } else {
        normalized
    }
}

/// A regular file, links followed, that the user may execute: Node's `stat`
/// and `fs.access(path, X_OK)`.
fn is_executable_file(path: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
        && CString::new(path).is_ok_and(|path| {
            // SAFETY: a plain system call on a NUL-terminated path.
            unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
        })
}

/// `findUnixShellFile`: the shell itself when it holds a `/`, else the first
/// directory of `search_path` that has it; `None` when there is no such file.
/// Relative paths resolve against the core's working directory.
pub fn find_file(shell: &str, search_path: &str) -> Option<String> {
    if shell.is_empty() {
        return None;
    }
    if shell.contains('/') {
        return is_executable_file(shell).then(|| shell.to_string());
    }
    search_path
        .split(':')
        .filter(|directory| !directory.is_empty())
        .map(|directory| posix_join(directory, shell))
        .find(|candidate| is_executable_file(candidate))
}

/// The file of `shell` on `search_path`, looked for in one blocking task.
pub async fn look_up(shell: String, search_path: String) -> Lookup {
    let finding = shell.clone();
    let path = tokio::task::spawn_blocking(move || find_file(&finding, &search_path))
        .await
        .unwrap_or(None);
    Lookup { shell, path }
}

/// Answers `look-up-terminal-shell` for every view, on the `PATH` of the
/// shell sync's environment, which the request waits for.
pub fn register(
    channels: &mut Channels,
    shell_env: impl Fn() -> ShellEnv + Send + Sync + 'static,
) -> Result<(), DuplicateChannel> {
    channels.answer(LOOK_UP_TERMINAL_SHELL, move |text: String, _| {
        let shell_env = shell_env();
        async move {
            // The account is read at each request (FR-006).
            let shell = shell_of(Some(&text));
            let vars = shell_env.vars().await;
            let search_path = vars.get("PATH").cloned().unwrap_or_default();
            Ok(look_up(shell, search_path).await)
        }
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::super::shell_env::choose_shell;
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "freelens-terminal-shell-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn dir(&self, name: &str) -> String {
            let path = self.0.join(name);
            fs::create_dir_all(&path).unwrap();
            path.to_string_lossy().into_owned()
        }

        fn file(&self, path: &str, mode: u32) -> String {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            path.to_string_lossy().into_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn joined(dirs: &[&str]) -> String {
        dirs.join(":")
    }

    // The join, against Node's own `path.posix.join` (research R3).

    #[test]
    fn the_join_is_node_s() {
        for (dir, name, node) in [
            ("/usr/bin", "zsh", "/usr/bin/zsh"),
            ("/usr/bin/", "zsh", "/usr/bin/zsh"),
            ("/usr//bin", "zsh", "/usr/bin/zsh"),
            ("/usr/./bin", "zsh", "/usr/bin/zsh"),
            ("/usr/../bin", "zsh", "/bin/zsh"),
            ("/..", "zsh", "/zsh"),
            (".", "zsh", "zsh"),
            ("bin", "zsh", "bin/zsh"),
            ("../bin", "zsh", "../bin/zsh"),
            ("", "zsh", "zsh"),
            ("/", "zsh", "/zsh"),
            ("a/b/../../..", "zsh", "../zsh"),
            ("/usr/bin", "..", "/usr"),
            ("./bin/", "zsh", "bin/zsh"),
            ("../../x", "zsh", "../../x/zsh"),
            ("/usr/bin", ".", "/usr/bin"),
        ] {
            assert_eq!(posix_join(dir, name), node, "join({dir:?}, {name:?})");
        }
    }

    // pc/features/terminal-shell-lookup/main/__tests__/look-up-terminal-shell.test.ts,
    // "on macOS and Linux" (research R9)

    #[test]
    fn a_name_is_found_on_the_search_path() {
        let tmp = TempDir::new();
        let fish = tmp.file("local/bin/fish", 0o755);
        let search = joined(&[&tmp.dir("local/bin"), &tmp.dir("bin")]);
        assert_eq!(find_file("fish", &search), Some(fish));
    }

    #[test]
    fn a_path_is_its_own_file() {
        let tmp = TempDir::new();
        let zsh = tmp.file("bin/zsh", 0o755);
        assert_eq!(find_file(&zsh, ""), Some(zsh.clone()));
    }

    #[test]
    fn a_file_without_execute_is_not_found() {
        let tmp = TempDir::new();
        let notes = tmp.file("usr/bin/notes", 0o644);
        assert_eq!(find_file("notes", &tmp.dir("usr/bin")), None);
        assert_eq!(find_file(&notes, ""), None);
    }

    #[test]
    fn a_directory_is_not_found() {
        let tmp = TempDir::new();
        let nu = tmp.dir("usr/bin/nu");
        fs::set_permissions(&nu, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_file("nu", &tmp.dir("usr/bin")), None);
        assert_eq!(find_file(&nu, ""), None);
    }

    #[test]
    fn a_name_off_the_search_path_is_not_found() {
        let tmp = TempDir::new();
        tmp.file("bin/zsh", 0o755);
        assert_eq!(find_file("elvish", &tmp.dir("bin")), None);
        assert_eq!(find_file("elvish", ""), None);
    }

    // The surroundings (research R9)

    #[test]
    fn empty_and_repeated_entries_are_skipped_and_the_first_directory_wins() {
        let tmp = TempDir::new();
        let first = tmp.file("one/zsh", 0o755);
        tmp.file("two/zsh", 0o755);
        let (one, two) = (tmp.dir("one"), tmp.dir("two"));
        let search = format!(":{two}::{one}:{two}:");
        assert_eq!(
            find_file("zsh", &search),
            Some(format!("{}/zsh", tmp.dir("two")))
        );
        assert_eq!(find_file("zsh", &format!("::{one}")), Some(first));
    }

    #[test]
    fn a_link_is_found_and_named_as_the_link() {
        let tmp = TempDir::new();
        let target = tmp.file("real/zsh", 0o755);
        let link = tmp.0.join("links/zsh");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&target, &link).unwrap();
        let link = link.to_string_lossy().into_owned();
        assert_eq!(find_file("zsh", &tmp.dir("links")), Some(link.clone()));
        assert_eq!(find_file(&link, ""), Some(link));
    }

    #[test]
    fn a_link_to_a_directory_is_not_found() {
        let tmp = TempDir::new();
        let target = tmp.dir("real/nu");
        let link = tmp.0.join("links/nu");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(Path::new(&target), &link).unwrap();
        assert_eq!(find_file("nu", &tmp.dir("links")), None);
    }

    #[test]
    fn spaces_and_the_tilde_are_taken_as_they_are() {
        let tmp = TempDir::new();
        tmp.file("bin/zsh", 0o755);
        let bin = tmp.dir("bin");
        assert_eq!(find_file(" zsh", &bin), None);
        assert_eq!(find_file("zsh ", &bin), None);
        assert_eq!(find_file("~/bin/zsh", &bin), None);
    }

    #[test]
    fn a_file_that_loses_its_execute_bit_is_found_no_more() {
        let tmp = TempDir::new();
        let zsh = tmp.file("bin/zsh", 0o755);
        let bin = tmp.dir("bin");
        assert_eq!(find_file("zsh", &bin), Some(zsh.clone()));
        fs::set_permissions(&zsh, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(find_file("zsh", &bin), None);
    }

    #[test]
    fn the_json_has_no_path_member_without_a_file() {
        let found = Lookup {
            shell: "zsh".into(),
            path: Some("/bin/zsh".into()),
        };
        let missing = Lookup {
            shell: "elvish".into(),
            path: None,
        };
        assert_eq!(
            serde_json::to_string(&found).unwrap(),
            r#"{"shell":"zsh","path":"/bin/zsh"}"#
        );
        assert_eq!(
            serde_json::to_string(&missing).unwrap(),
            r#"{"shell":"elvish"}"#
        );
    }

    #[tokio::test]
    async fn look_up_answers_the_shell_and_its_file() {
        let tmp = TempDir::new();
        let zsh = tmp.file("bin/zsh", 0o755);
        assert_eq!(
            look_up("zsh".into(), tmp.dir("bin")).await,
            Lookup {
                shell: "zsh".into(),
                path: Some(zsh)
            }
        );
        assert_eq!(
            look_up(String::new(), tmp.dir("bin")).await,
            Lookup {
                shell: String::new(),
                path: None
            }
        );
    }

    /// SC-002: the core's own work for a lookup, as the channel's handler
    /// does it, on the `PATH` of the test process. Run it with
    /// `cargo test --release --lib lookup_handler_time -- --ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "a measurement, run by hand"]
    async fn lookup_handler_time() {
        let path = std::env::var("PATH").unwrap_or_default();
        println!("PATH entries: {}", path.split(':').count());
        for text in ["", "zsh", "/bin/zsh"] {
            let started = std::time::Instant::now();
            for _ in 0..1000 {
                look_up(shell_of(Some(text)), path.clone()).await;
            }
            println!("{text:?}: {:?} per lookup", started.elapsed() / 1000);
        }
    }

    // The empty text (User Story 2): the chooser's shell, looked up as any
    // other (research R9)

    #[test]
    fn the_empty_text_is_the_login_shell() {
        let tmp = TempDir::new();
        let bash = tmp.file("bin/bash", 0o755);
        let zsh = tmp.file("bin/zsh", 0o755);
        let shell = choose_shell(Some(""), Some(&bash), Some(&zsh), None);
        assert_eq!(shell, bash);
        assert_eq!(find_file(&shell, "/usr/bin:/bin"), Some(bash));
    }

    #[test]
    fn the_empty_text_without_a_login_shell() {
        let tmp = TempDir::new();
        let zsh = tmp.file("bin/zsh", 0o755);
        let shell = choose_shell(Some(""), None, Some(&zsh), None);
        assert_eq!(shell, zsh);
        assert_eq!(find_file(&shell, "/usr/bin:/bin"), Some(zsh));
    }

    #[test]
    fn the_empty_text_falls_back_to_ptyshell_then_zsh() {
        let tmp = TempDir::new();
        let sh = tmp.file("bin/sh", 0o755);
        let zsh = tmp.file("bin/zsh", 0o755);
        let shell = choose_shell(Some(""), None, Some(""), Some(&sh));
        assert_eq!(shell, sh);
        assert_eq!(find_file(&shell, ""), Some(sh));
        let shell = choose_shell(Some(""), None, None, None);
        assert_eq!(shell, "zsh");
        assert_eq!(find_file(&shell, &tmp.dir("bin")), Some(zsh));
    }
}
