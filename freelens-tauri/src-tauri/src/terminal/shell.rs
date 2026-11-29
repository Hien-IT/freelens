/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! A terminal's shell, its arguments, its directory, its environment and the
//! init scripts of a cluster terminal (`specs/005-terminal-pty`,
//! contracts/environment.md, research R7 to R9), ported from the macOS paths of
//! `main/shell-session/` and `main/kubectl/kubectl.ts` `writeInitScripts`.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::foundation::shell_env::Env;

/// The `TERM_PROGRAM` of a terminal, the Electron build's application name.
pub const TERM_PROGRAM: &str = "Freelens";
const INIT_SCRIPT_HEADER: &str = "# freelens-initscript v4";

/// The shell's base name in lower case, without `.exe`.
pub fn shell_name(shell: &str) -> String {
    let base = Path::new(shell)
        .file_name()
        .map_or_else(
            || shell.to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
        .to_lowercase();
    base.strip_suffix(".exe")
        .map(str::to_string)
        .unwrap_or(base)
}

/// The arguments of a standalone terminal's shell: the user's own login shell.
pub fn standalone_args(shell: &str) -> Vec<String> {
    match shell_name(shell).as_str() {
        "bash" | "fish" | "zsh" => vec!["--login".into()],
        _ => Vec::new(),
    }
}

/// What the arguments of a cluster terminal's shell name.
pub struct ClusterArgs<'a> {
    /// The directory of the init scripts, when they were written.
    pub init_dir: Option<&'a Path>,
    pub path_prefix: &'a [PathBuf],
    pub path_suffix: &'a [PathBuf],
    pub kubeconfig: &'a Path,
    pub cache: &'a Path,
}

/// The arguments of a cluster terminal's shell (`getShellArgs`).
pub fn cluster_args(shell: &str, args: &ClusterArgs) -> Vec<String> {
    match shell_name(shell).as_str() {
        "bash" => match args.init_dir {
            Some(dir) => vec![
                "--init-file".into(),
                dir.join(".bash_set_path").to_string_lossy().into_owned(),
            ],
            None => vec!["--norc".into()],
        },
        "fish" => {
            let path = args
                .path_prefix
                .iter()
                .map(|dir| dir.to_string_lossy().into_owned())
                .chain(["$PATH".to_string()])
                .chain(
                    args.path_suffix
                        .iter()
                        .map(|dir| dir.to_string_lossy().into_owned()),
                )
                .collect::<Vec<_>>()
                .join(":");
            vec![
                "--login".into(),
                "--init-command".into(),
                format!(
                    "export PATH=\"{path}\"; export KUBECONFIG=\"{}\"; export KUBECACHEDIR=\"{}\"",
                    args.kubeconfig.display(),
                    args.cache.display()
                ),
            ]
        }
        "zsh" => vec!["--login".into()],
        _ => Vec::new(),
    }
}

/// The first existing directory of the cluster's `terminalCWD`, the
/// environment's `HOME`, the account's home and `/Users`; else `.`.
pub fn working_directory(cwd: Option<&str>, env: &Env, account_home: &Path) -> PathBuf {
    let home = env.get("HOME").map(String::as_str);
    let account_home = account_home.to_string_lossy();
    [cwd, home, Some(account_home.as_ref()), Some("/Users")]
        .into_iter()
        .flatten()
        .filter(|candidate| !candidate.is_empty())
        .find(|candidate| Path::new(candidate).is_dir())
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// The variables only a terminal has (`getShellEnv`).
pub fn add_terminal_vars(env: &mut Env, shell: &str, version: &str) {
    env.insert("PTYSHELL".into(), shell.into());
    env.insert("PTYPID".into(), std::process::id().to_string());
    env.insert("TERM_PROGRAM".into(), TERM_PROGRAM.into());
    env.insert("TERM_PROGRAM_VERSION".into(), version.into());
    // node-pty sets `TERM` to the name the Electron build spawns with.
    env.insert("TERM".into(), "xterm-256color".into());
}

/// zsh of a cluster terminal starts from the init scripts' `.zlogin`.
pub fn add_zsh_vars(env: &mut Env, init_dir: &Path) {
    let shell = env.get("PTYSHELL").cloned().unwrap_or_default();
    if shell_name(&shell) != "zsh" {
        return;
    }
    let old = [env.get("ZDOTDIR"), env.get("HOME")]
        .into_iter()
        .flatten()
        .find(|value| !value.is_empty())
        .cloned();
    if let Some(old) = old {
        env.insert("OLD_ZDOTDIR".into(), old);
    }
    env.insert("ZDOTDIR".into(), init_dir.to_string_lossy().into_owned());
    env.insert("DISABLE_AUTO_UPDATE".into(), "true".into());
}

/// The lines both init scripts run to put the tools around the `PATH` the
/// user's profile left, each once.
fn set_path_lines(prefix: &[PathBuf], suffix: &[PathBuf]) -> Vec<String> {
    let join = |dirs: &[PathBuf]| {
        dirs.iter()
            .map(|dir| dir.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(":")
    };
    vec![
        format!("toolsprefix=\"{}\"", join(prefix)),
        format!("toolssuffix=\"{}\"", join(suffix)),
        "d=\":$PATH:\"".into(),
        "if test -n \"$toolsprefix\"; then d=${d//\":$toolsprefix:\"/:}; fi".into(),
        "if test -n \"$toolssuffix\"; then d=${d//\":$toolssuffix:\"/:}; fi".into(),
        "d=${d#:}".into(),
        "d=${d%:}".into(),
        "p=\"$toolsprefix\"".into(),
        "if test -n \"$d\"; then p=\"${p:+$p:}$d\"; fi".into(),
        "if test -n \"$toolssuffix\"; then p=\"${p:+$p:}$toolssuffix\"; fi".into(),
        "export PATH=\"$p\"".into(),
        "unset toolsprefix toolssuffix d p".into(),
    ]
}

const SAVE_CACHE_DIRECTORY: [&str; 5] = [
    "if test -n \"${KUBECACHEDIR+set}\"; then",
    "  tempkubecachedir=\"$KUBECACHEDIR\"",
    "else",
    "  unset tempkubecachedir",
    "fi",
];
const RESTORE_CACHE_DIRECTORY: [&str; 3] = [
    "if test -n \"${tempkubecachedir+set}\"; then",
    "  export KUBECACHEDIR=\"$tempkubecachedir\"",
    "fi",
];
const NO_PROXY_LINES: [&str; 5] = [
    "NO_PROXY=\",${NO_PROXY:-localhost},\"",
    "NO_PROXY=\"${NO_PROXY//,localhost,/,}\"",
    "NO_PROXY=\"${NO_PROXY//,127.0.0.1,/,}\"",
    "NO_PROXY=\"localhost,127.0.0.1${NO_PROXY%,}\"",
    "export NO_PROXY",
];

/// `.bash_set_path` and `.zlogin` of `writeInitScripts`.
pub fn init_scripts(prefix: &[PathBuf], suffix: &[PathBuf]) -> (String, String) {
    let set_path = set_path_lines(prefix, suffix);
    let mut bash: Vec<String> = vec![
        INIT_SCRIPT_HEADER.into(),
        "tempkubeconfig=\"$KUBECONFIG\"".into(),
    ];
    bash.extend(SAVE_CACHE_DIRECTORY.iter().map(|line| line.to_string()));
    bash.extend(
        [
            "test -f \"/etc/profile\" && . \"/etc/profile\"",
            "if test -f \"$HOME/.bash_profile\"; then",
            "  . \"$HOME/.bash_profile\"",
            "elif test -f \"$HOME/.bash_login\"; then",
            "  . \"$HOME/.bash_login\"",
            "elif test -f \"$HOME/.profile\"; then",
            "  . \"$HOME/.profile\"",
            "fi",
        ]
        .iter()
        .map(|line| line.to_string()),
    );
    bash.extend(set_path.iter().cloned());
    bash.push("export KUBECONFIG=\"$tempkubeconfig\"".into());
    bash.extend(RESTORE_CACHE_DIRECTORY.iter().map(|line| line.to_string()));
    bash.extend(NO_PROXY_LINES.iter().map(|line| line.to_string()));
    bash.push("unset tempkubeconfig tempkubecachedir".into());

    let mut zsh: Vec<String> = vec![
        INIT_SCRIPT_HEADER.into(),
        "tempkubeconfig=\"$KUBECONFIG\"".into(),
    ];
    zsh.extend(SAVE_CACHE_DIRECTORY.iter().map(|line| line.to_string()));
    zsh.extend(
        [
            "export ZDOTDIR=\"$OLD_ZDOTDIR\"",
            "test -f \"$OLD_ZDOTDIR/.zshenv\" && . \"$OLD_ZDOTDIR/.zshenv\"",
            "test -f \"$OLD_ZDOTDIR/.zprofile\" && . \"$OLD_ZDOTDIR/.zprofile\"",
            "test -f \"$OLD_ZDOTDIR/.zlogin\" && . \"$OLD_ZDOTDIR/.zlogin\"",
            "test -f \"$OLD_ZDOTDIR/.zshrc\" && . \"$OLD_ZDOTDIR/.zshrc\"",
        ]
        .iter()
        .map(|line| line.to_string()),
    );
    zsh.extend(set_path);
    zsh.push("export KUBECONFIG=\"$tempkubeconfig\"".into());
    zsh.extend(RESTORE_CACHE_DIRECTORY.iter().map(|line| line.to_string()));
    zsh.extend(NO_PROXY_LINES.iter().map(|line| line.to_string()));
    zsh.push("unset tempkubeconfig tempkubecachedir".into());
    zsh.push("unset OLD_ZDOTDIR".into());
    (bash.join("\n"), zsh.join("\n"))
}

/// Writes the init scripts into `dir`, as the Electron build writes them at
/// every cluster terminal's open, and returns `dir`.
pub fn write_init_scripts(
    dir: &Path,
    prefix: &[PathBuf],
    suffix: &[PathBuf],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let (bash, zsh) = init_scripts(prefix, suffix);
    for (name, content) in [(".bash_set_path", bash), (".zlogin", zsh)] {
        let path = dir.join(name);
        fs::write(&path, content)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    }
    Ok(dir.to_path_buf())
}

/// The composed environments of terminals, per `<scope>:<shell>`, as the
/// Electron build's `shellSessionEnvs` keeps them (data-model.md
/// "Environment cache entry").
#[derive(Default)]
pub struct EnvCache {
    entries: Mutex<HashMap<String, Arc<Env>>>,
}

impl EnvCache {
    pub fn get(&self, key: &str) -> Option<Arc<Env>> {
        self.entries
            .lock()
            .expect("the cache lock")
            .get(key)
            .cloned()
    }

    pub fn set(&self, key: &str, env: Arc<Env>) {
        self.entries
            .lock()
            .expect("the cache lock")
            .insert(key.to_string(), env);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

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
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    // pc/main/shell-session/standalone-shell-session/technical.test.ts and
    // local-shell-session/technical.test.ts, macOS (research R17)

    #[test]
    fn the_shell_name_is_its_base_name_in_lower_case() {
        assert_eq!(shell_name("/bin/zsh"), "zsh");
        assert_eq!(shell_name("/opt/homebrew/bin/Fish"), "fish");
        assert_eq!(shell_name("bash.EXE"), "bash");
        assert_eq!(shell_name("nu"), "nu");
    }

    #[test]
    fn a_standalone_shell_is_a_login_shell() {
        for shell in ["/bin/zsh", "/bin/bash", "/opt/homebrew/bin/fish"] {
            assert_eq!(standalone_args(shell), ["--login"], "{shell}");
        }
        assert!(standalone_args("/opt/homebrew/bin/nu").is_empty());
    }

    #[test]
    fn a_cluster_shell_gets_its_init_scripts_or_its_path() {
        let prefix = [PathBuf::from("/data/binaries/kubectl/1.37.2")];
        let suffix = [PathBuf::from("/app/bin")];
        let init = Path::new("/data/binaries/kubectl/1.37.2");
        let args = |init_dir: Option<&Path>, shell: &str| {
            cluster_args(
                shell,
                &ClusterArgs {
                    init_dir,
                    path_prefix: &prefix,
                    path_suffix: &suffix,
                    kubeconfig: Path::new("/data/proxy-kubeconfigs/c1-pkc"),
                    cache: Path::new("/data/proxy-kubeconfigs/c1-cache"),
                },
            )
        };
        assert_eq!(
            args(Some(init), "/bin/bash"),
            [
                "--init-file",
                "/data/binaries/kubectl/1.37.2/.bash_set_path"
            ]
        );
        assert_eq!(args(None, "/bin/bash"), ["--norc"]);
        assert_eq!(args(Some(init), "/bin/zsh"), ["--login"]);
        assert_eq!(
            args(Some(init), "/opt/homebrew/bin/fish"),
            [
                "--login",
                "--init-command",
                "export PATH=\"/data/binaries/kubectl/1.37.2:$PATH:/app/bin\"; export KUBECONFIG=\"/data/proxy-kubeconfigs/c1-pkc\"; export KUBECACHEDIR=\"/data/proxy-kubeconfigs/c1-cache\""
            ]
        );
        assert!(args(Some(init), "/opt/homebrew/bin/nu").is_empty());
    }

    #[test]
    fn the_working_directory_is_the_first_that_exists() {
        let tmp = TempDir::new();
        let cwd = tmp.0.join("work");
        let home = tmp.0.join("home");
        let account = tmp.0.join("account");
        for dir in [&cwd, &home, &account] {
            fs::create_dir_all(dir).unwrap();
        }
        let with_home = env(&[("HOME", &home.to_string_lossy())]);
        let cwd_text = cwd.to_string_lossy();
        assert_eq!(
            working_directory(Some(&cwd_text), &with_home, &account),
            cwd
        );
        assert_eq!(working_directory(None, &with_home, &account), home);
        assert_eq!(working_directory(Some(""), &with_home, &account), home);
        assert_eq!(
            working_directory(Some("/no/such/dir"), &with_home, &account),
            home
        );
        let file = tmp.0.join("file");
        fs::write(&file, "").unwrap();
        let home_is_a_file = env(&[("HOME", &file.to_string_lossy())]);
        assert_eq!(working_directory(None, &home_is_a_file, &account), account);
        assert_eq!(
            working_directory(None, &env(&[]), Path::new("/no/such/home")),
            PathBuf::from("/Users")
        );
    }

    #[test]
    fn a_terminal_has_its_own_variables() {
        let mut terminal = env(&[("PATH", "/usr/bin")]);
        add_terminal_vars(&mut terminal, "/bin/zsh", "0.1.0");
        assert_eq!(terminal["PTYSHELL"], "/bin/zsh");
        assert_eq!(terminal["PTYPID"], std::process::id().to_string());
        assert_eq!(terminal["TERM_PROGRAM"], "Freelens");
        assert_eq!(terminal["TERM_PROGRAM_VERSION"], "0.1.0");
        assert_eq!(terminal["TERM"], "xterm-256color");
    }

    #[test]
    fn zsh_of_a_cluster_terminal_starts_from_the_init_scripts() {
        let init = Path::new("/data/binaries/kubectl/1.37.2");
        let mut zsh = env(&[("PTYSHELL", "/bin/zsh"), ("HOME", "/Users/u")]);
        add_zsh_vars(&mut zsh, init);
        assert_eq!(zsh["OLD_ZDOTDIR"], "/Users/u");
        assert_eq!(zsh["ZDOTDIR"], "/data/binaries/kubectl/1.37.2");
        assert_eq!(zsh["DISABLE_AUTO_UPDATE"], "true");
        let mut own = env(&[
            ("PTYSHELL", "/bin/zsh"),
            ("HOME", "/Users/u"),
            ("ZDOTDIR", "/Users/u/.config/zsh"),
        ]);
        add_zsh_vars(&mut own, init);
        assert_eq!(own["OLD_ZDOTDIR"], "/Users/u/.config/zsh");
        let mut bash = env(&[("PTYSHELL", "/bin/bash"), ("HOME", "/Users/u")]);
        add_zsh_vars(&mut bash, init);
        assert!(!bash.contains_key("ZDOTDIR"));
    }

    #[test]
    fn the_init_scripts_start_with_their_header_and_are_readable() {
        let tmp = TempDir::new();
        let dir = tmp.0.join("kubectl/1.37.2");
        let written = write_init_scripts(
            &dir,
            std::slice::from_ref(&dir),
            &[PathBuf::from("/app/bin")],
        )
        .unwrap();
        assert_eq!(written, dir);
        for name in [".bash_set_path", ".zlogin"] {
            let path = dir.join(name);
            let content = fs::read_to_string(&path).unwrap();
            assert!(content.starts_with("# freelens-initscript v4\n"), "{name}");
            assert!(content.contains("toolssuffix=\"/app/bin\""), "{name}");
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o644, "{name}");
        }
        assert!(
            fs::read_to_string(dir.join(".zlogin"))
                .unwrap()
                .ends_with("unset OLD_ZDOTDIR")
        );
    }

    #[test]
    fn the_cache_keeps_an_environment_per_key() {
        let cache = EnvCache::default();
        assert!(cache.get("standalone:/bin/zsh").is_none());
        cache.set("standalone:/bin/zsh", Arc::new(env(&[("A", "1")])));
        assert_eq!(cache.get("standalone:/bin/zsh").unwrap()["A"], "1");
        assert!(cache.get("standalone:/bin/bash").is_none());
    }
}
