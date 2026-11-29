/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! Launch options, as `specs/001-tauri-shell-spike/contracts/launch-options.md`
//! specifies them.

use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOptions {
    /// `--kubeconfig=<path>`, resolved against the working directory: a file
    /// synced for the run beside the syncs of the settings, never written to
    /// them (`specs/008-main-catalog`, FR-021). `--kubeconfig=none` and no
    /// option add nothing.
    pub kubeconfig: Option<PathBuf>,
    /// `--open-cluster=<context name>`: opened once the catalog is shown, for
    /// measurement runs.
    pub open_cluster: Option<String>,
    /// `--messaging-check`: registers the check-only channels and runs the
    /// rounds of `specs/002-messaging-for-tauri/contracts/check-log.md`.
    pub messaging_check: bool,
    /// `--frames-check`: registers the check-only channels and runs the steps
    /// of `specs/004-cluster-frames/contracts/frames-log.md`.
    pub frames_check: bool,
    /// `--data-dir=<path>`: the data directory to use instead of the Electron
    /// build's, resolved against the working directory; for measurements and
    /// tests (`specs/007-main-foundation`, research R6).
    pub data_dir: Option<PathBuf>,
    /// `--catalog-dump=<path>`: appends each catalog the core sends to this
    /// file, one JSON line each, resolved against the working directory; for
    /// measurements and tests (`specs/008-main-catalog`, research R12).
    pub catalog_dump: Option<PathBuf>,
    /// `--scenario=lists`, `--scenario=apply`, `--scenario=shell-lookup`,
    /// `--scenario=terminal` or `--scenario=port-forward`: the pages run the
    /// scenario themselves and mark each step with the wall clock, for
    /// measurements (`specs/009-main-cluster-connection`, research R15;
    /// `specs/010-main-kube-tools`, research R13; `specs/011-main-shell-env`,
    /// research R7; `specs/005-terminal-pty`, research R16;
    /// `specs/012-main-port-forward`, research R10).
    pub scenario: Option<Scenario>,
    /// `--messages-dump=<path>`: appends every message the core sends to this
    /// file, one JSON line each, resolved against the working directory; for
    /// measurements and tests (`specs/009-main-cluster-connection`, research
    /// R17).
    pub messages_dump: Option<PathBuf>,
    /// `--shell-env-dump=<path>`: once the shell sync has ended, writes the
    /// environment of a login shell of the terminal's shell, composed as the
    /// kube tools compose it without a cluster, to this file, once, resolved
    /// against the working directory; for measurements
    /// (`specs/011-main-shell-env`, research R8).
    pub shell_env_dump: Option<PathBuf>,
}

/// A scenario the pages run for measurements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    /// Open the cluster, Config Maps with All Namespaces, then Pods.
    Lists,
    /// Open the cluster and apply two ConfigMaps from its frame
    /// (`specs/010-main-kube-tools`, research R13).
    Apply,
    /// Time `look-up-terminal-shell` from the main window
    /// (`specs/011-main-shell-env`, research R7).
    ShellLookup,
    /// Expose the docks to the measurement script of
    /// `specs/005-terminal-pty`, research R16.
    Terminal,
    /// Restore, stop and restart the saved port forwards of the cluster's
    /// frame (`specs/012-main-port-forward`, research R10).
    PortForward,
}

impl Scenario {
    /// The flag the pages read from their query.
    pub fn flag(self) -> &'static str {
        match self {
            Self::Lists => "scenario=lists",
            Self::Apply => "scenario=apply",
            Self::ShellLookup => "scenario=shell-lookup",
            Self::Terminal => "scenario=terminal",
            Self::PortForward => "scenario=port-forward",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum OptionsError {
    Unknown(String),
    MissingValue(String),
}

impl fmt::Display for OptionsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(option) => write!(f, "unknown option: {option}"),
            Self::MissingValue(option) => write!(f, "option {option} needs a value"),
        }
    }
}

/// Parses the process arguments, without the program name.
pub fn parse<I>(args: I, cwd: &Path) -> Result<LaunchOptions, OptionsError>
where
    I: IntoIterator<Item = String>,
{
    let mut kubeconfig = None;
    let mut open_cluster = None;
    let mut messaging_check = false;
    let mut frames_check = false;
    let mut data_dir = None;
    let mut catalog_dump = None;
    let mut scenario = None;
    let mut messages_dump = None;
    let mut shell_env_dump = None;

    for arg in args {
        match arg.split_once('=') {
            Some(("--kubeconfig", "")) => return Err(OptionsError::MissingValue(arg)),
            Some(("--kubeconfig", "none")) => kubeconfig = None,
            Some(("--kubeconfig", path)) => kubeconfig = Some(cwd.join(path)),
            Some(("--open-cluster", "")) => return Err(OptionsError::MissingValue(arg)),
            Some(("--open-cluster", name)) => open_cluster = Some(name.to_string()),
            Some(("--data-dir", "")) => return Err(OptionsError::MissingValue(arg)),
            Some(("--data-dir", path)) => data_dir = Some(cwd.join(path)),
            Some(("--catalog-dump", "")) => return Err(OptionsError::MissingValue(arg)),
            Some(("--catalog-dump", path)) => catalog_dump = Some(cwd.join(path)),
            Some(("--scenario", "lists")) => scenario = Some(Scenario::Lists),
            Some(("--scenario", "apply")) => scenario = Some(Scenario::Apply),
            Some(("--scenario", "shell-lookup")) => scenario = Some(Scenario::ShellLookup),
            Some(("--scenario", "terminal")) => scenario = Some(Scenario::Terminal),
            Some(("--scenario", "port-forward")) => scenario = Some(Scenario::PortForward),
            Some(("--messages-dump", "")) => return Err(OptionsError::MissingValue(arg)),
            Some(("--messages-dump", path)) => messages_dump = Some(cwd.join(path)),
            Some(("--shell-env-dump", "")) => return Err(OptionsError::MissingValue(arg)),
            Some(("--shell-env-dump", path)) => shell_env_dump = Some(cwd.join(path)),
            None if arg == "--messaging-check" => messaging_check = true,
            None if arg == "--frames-check" => frames_check = true,
            None if [
                "--kubeconfig",
                "--open-cluster",
                "--data-dir",
                "--catalog-dump",
                "--scenario",
                "--messages-dump",
                "--shell-env-dump",
            ]
            .contains(&arg.as_str()) =>
            {
                return Err(OptionsError::MissingValue(arg));
            }
            _ => return Err(OptionsError::Unknown(arg)),
        }
    }

    Ok(LaunchOptions {
        kubeconfig,
        open_cluster,
        messaging_check,
        frames_check,
        data_dir,
        catalog_dump,
        scenario,
        messages_dump,
        shell_env_dump,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<LaunchOptions, OptionsError> {
        parse(args.iter().map(|arg| arg.to_string()), Path::new("/work"))
    }

    #[test]
    fn no_option_adds_no_file() {
        assert_eq!(parse_args(&[]).unwrap().kubeconfig, None);
    }

    #[test]
    fn a_path_is_resolved_against_the_working_directory() {
        assert_eq!(
            parse_args(&["--kubeconfig=configs/kind.yaml"])
                .unwrap()
                .kubeconfig,
            Some(PathBuf::from("/work/configs/kind.yaml"))
        );
        assert_eq!(
            parse_args(&["--kubeconfig=/abs/kind.yaml"])
                .unwrap()
                .kubeconfig,
            Some(PathBuf::from("/abs/kind.yaml"))
        );
    }

    #[test]
    fn none_adds_no_file() {
        assert_eq!(parse_args(&["--kubeconfig=none"]).unwrap().kubeconfig, None);
    }

    #[test]
    fn a_missing_value_is_an_error() {
        assert_eq!(
            parse_args(&["--kubeconfig"]),
            Err(OptionsError::MissingValue("--kubeconfig".into()))
        );
        assert_eq!(
            parse_args(&["--kubeconfig="]),
            Err(OptionsError::MissingValue("--kubeconfig=".into()))
        );
    }

    #[test]
    fn an_unknown_option_is_an_error() {
        assert_eq!(
            parse_args(&["--verbose"]),
            Err(OptionsError::Unknown("--verbose".into()))
        );
        assert_eq!(
            parse_args(&["--kube=x"]),
            Err(OptionsError::Unknown("--kube=x".into()))
        );
    }

    #[test]
    fn open_cluster_names_a_context() {
        let options = parse_args(&["--kubeconfig=none", "--open-cluster=kind-x"]).unwrap();
        assert_eq!(options.open_cluster.as_deref(), Some("kind-x"));
        assert_eq!(parse_args(&[]).unwrap().open_cluster, None);
        for arg in ["--open-cluster", "--open-cluster="] {
            assert_eq!(
                parse_args(&[arg]),
                Err(OptionsError::MissingValue(arg.into()))
            );
        }
    }

    #[test]
    fn messaging_check_takes_no_value() {
        assert!(parse_args(&["--messaging-check"]).unwrap().messaging_check);
        assert!(!parse_args(&[]).unwrap().messaging_check);
        assert_eq!(
            parse_args(&["--messaging-check=yes"]),
            Err(OptionsError::Unknown("--messaging-check=yes".into()))
        );
    }

    #[test]
    fn frames_check_takes_no_value() {
        assert!(parse_args(&["--frames-check"]).unwrap().frames_check);
        assert!(!parse_args(&[]).unwrap().frames_check);
        assert!(!parse_args(&["--messaging-check"]).unwrap().frames_check);
        assert_eq!(
            parse_args(&["--frames-check=yes"]),
            Err(OptionsError::Unknown("--frames-check=yes".into()))
        );
    }

    #[test]
    fn data_dir_is_resolved_against_the_working_directory() {
        assert_eq!(parse_args(&[]).unwrap().data_dir, None);
        assert_eq!(
            parse_args(&["--data-dir=seed"]).unwrap().data_dir,
            Some(PathBuf::from("/work/seed"))
        );
        assert_eq!(
            parse_args(&["--data-dir=/tmp/seed"]).unwrap().data_dir,
            Some(PathBuf::from("/tmp/seed"))
        );
        for arg in ["--data-dir", "--data-dir="] {
            assert_eq!(
                parse_args(&[arg]),
                Err(OptionsError::MissingValue(arg.into()))
            );
        }
    }

    #[test]
    fn messages_dump_is_resolved_against_the_working_directory() {
        assert_eq!(parse_args(&[]).unwrap().messages_dump, None);
        assert_eq!(
            parse_args(&["--messages-dump=out/messages.jsonl"])
                .unwrap()
                .messages_dump,
            Some(PathBuf::from("/work/out/messages.jsonl"))
        );
        for arg in ["--messages-dump", "--messages-dump="] {
            assert_eq!(
                parse_args(&[arg]),
                Err(OptionsError::MissingValue(arg.into()))
            );
        }
    }

    #[test]
    fn shell_env_dump_is_resolved_against_the_working_directory() {
        assert_eq!(parse_args(&[]).unwrap().shell_env_dump, None);
        assert_eq!(
            parse_args(&["--shell-env-dump=out/shell-env.json"])
                .unwrap()
                .shell_env_dump,
            Some(PathBuf::from("/work/out/shell-env.json"))
        );
        for arg in ["--shell-env-dump", "--shell-env-dump="] {
            assert_eq!(
                parse_args(&[arg]),
                Err(OptionsError::MissingValue(arg.into()))
            );
        }
    }

    #[test]
    fn scenario_names_shell_lookup() {
        let scenario = parse_args(&["--scenario=shell-lookup"]).unwrap().scenario;
        assert_eq!(scenario, Some(Scenario::ShellLookup));
        assert_eq!(Scenario::ShellLookup.flag(), "scenario=shell-lookup");
    }

    #[test]
    fn scenario_names_terminal() {
        let scenario = parse_args(&["--scenario=terminal"]).unwrap().scenario;
        assert_eq!(scenario, Some(Scenario::Terminal));
        assert_eq!(Scenario::Terminal.flag(), "scenario=terminal");
    }

    #[test]
    fn scenario_names_port_forward() {
        let scenario = parse_args(&["--scenario=port-forward"]).unwrap().scenario;
        assert_eq!(scenario, Some(Scenario::PortForward));
        assert_eq!(Scenario::PortForward.flag(), "scenario=port-forward");
    }

    #[test]
    fn scenario_names_lists_and_apply_only() {
        assert_eq!(parse_args(&[]).unwrap().scenario, None);
        assert_eq!(
            parse_args(&["--scenario=lists"]).unwrap().scenario,
            Some(Scenario::Lists)
        );
        assert_eq!(
            parse_args(&["--scenario=apply"]).unwrap().scenario,
            Some(Scenario::Apply)
        );
        assert_eq!(
            parse_args(&["--scenario=other"]),
            Err(OptionsError::Unknown("--scenario=other".into()))
        );
        assert_eq!(
            parse_args(&["--scenario"]),
            Err(OptionsError::MissingValue("--scenario".into()))
        );
    }

    #[test]
    fn catalog_dump_is_resolved_against_the_working_directory() {
        assert_eq!(parse_args(&[]).unwrap().catalog_dump, None);
        assert_eq!(
            parse_args(&["--catalog-dump=out/catalog.json"])
                .unwrap()
                .catalog_dump,
            Some(PathBuf::from("/work/out/catalog.json"))
        );
        for arg in ["--catalog-dump", "--catalog-dump="] {
            assert_eq!(
                parse_args(&[arg]),
                Err(OptionsError::MissingValue(arg.into()))
            );
        }
    }
}
