# Contract: The Shell and Its Environment

FR-006 to FR-009; research R7 to R10. As the Electron build's
`main/shell-session/` does on macOS.

## The shell

`terminal_shell(&preferences)` of spec 011, read at each open. Its name is the
base name in lower case.

| Shell     | Cluster terminal                                                                                           | Standalone terminal |
| --------- | ---------------------------------------------------------------------------------------------------------- | ------------------- |
| `bash`    | `--init-file <dir>/.bash_set_path`, or `--norc` if the init scripts could not be written                   | `--login`           |
| `zsh`     | `--login`                                                                                                  | `--login`           |
| `fish`    | `--login --init-command 'export PATH=<path>; export KUBECONFIG=<kubeconfig>; export KUBECACHEDIR=<cache>'` | `--login`           |
| any other | none                                                                                                       | none                |

`<dir>` is the directory of the cluster's kubectl version (contracts of spec
010).

## The working directory

The first existing directory of: the cluster's `terminalCWD` preference
(cluster terminals), `HOME` of the environment, the account's home directory,
`/Users`; else `.`.

## The size

80 columns and 30 rows until the view's first `resize`.

## The environment

In this order:

1. **Base**: the cached `login_environment(shell)` for
   `<clusterId|standalone>:<shell>`, refreshed in the background; on a miss,
   read and waited for. On a failed read: the shell sync's environment, and
   the read's reason as an error status.
2. **Kube tools** (spec 010): `KubeTools::environment(base, tools, access, https_proxy)`:
   - cluster and node terminals: the tools of `for_cluster`, the cluster's
     proxy kubeconfig, the cluster's `httpsProxy` preference;
   - standalone terminals: the tools of `without_cluster`, no access, the
     application's `httpsProxy` setting.
3. **Terminal variables**:

   | Variable               | Value                     |
   | ---------------------- | ------------------------- |
   | `PTYSHELL`             | the shell                 |
   | `PTYPID`               | the core's process id     |
   | `TERM_PROGRAM`         | `Freelens`                |
   | `TERM_PROGRAM_VERSION` | the Tauri build's version |
   | `TERM`                 | `xterm-256color`          |

4. **zsh of a cluster terminal**, when the init scripts were written:
   `OLD_ZDOTDIR` = the base's `ZDOTDIR`, else its `HOME`; `ZDOTDIR` = `<dir>`;
   `DISABLE_AUTO_UPDATE` = `true`.

Compared with the Electron build under the same settings, only the values
that name the application differ: `PTYPID`, `TERM_PROGRAM`,
`TERM_PROGRAM_VERSION`, the bundled binaries' directory in `PATH`, and the
paths of the proxy kubeconfig, its cache and the secret of spec 010.

## The init scripts

`<dir>/.bash_set_path` and `<dir>/.zlogin`, mode 0644, first line
`# freelens-initscript v4`, written before every cluster terminal's shell
starts, as the Electron build writes them, with the content of
`main/kubectl/kubectl.ts` `writeInitScripts`:

- `.bash_set_path`: keeps `KUBECONFIG` and `KUBECACHEDIR`; sources
  `/etc/profile`, then the first of `~/.bash_profile`, `~/.bash_login`,
  `~/.profile`; rebuilds `PATH` as the prefix, the remaining entries without
  repeats, the suffix; restores `KUBECONFIG` and `KUBECACHEDIR`; puts
  `localhost,127.0.0.1` in front of `NO_PROXY`.
- `.zlogin`: sets `ZDOTDIR` back to `OLD_ZDOTDIR`; sources `.zshenv`,
  `.zprofile`, `.zlogin`, `.zshrc` from it; the same `PATH`, `KUBECONFIG`,
  `KUBECACHEDIR` and `NO_PROXY` steps; unsets `OLD_ZDOTDIR`.

A failure to write them: the status error
`Failed to write the shell init scripts for kubectl v<v> (<error>) - starting the shell without them`.

## The status lines

| Terminal   | Lines, in order                                                                                                                        |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| cluster    | `Starting cluster proxy ...`, `Checking kubectl v<v> ...`, [kubectl phases], [`Resolving shell environment ...`], `Starting shell ...` |
| node       | the cluster's, then `Creating node shell pod ...`, `Waiting for the node shell pod ...`, `Starting shell ...`                          |
| standalone | [`Resolving shell environment ...`], `Starting shell ...`                                                                              |

- kubectl phases (spec 010's `Progress`): `Waiting for another Freelens process to prepare kubectl v<v> ...`,
  `Downloading kubectl v<v> ...`, `Verifying kubectl v<v> ...` as info;
  `Downloading kubectl v<v>  <pct>%  <bytes> / <total>` at most every
  200 ms; its problems as errors.
- `Resolving shell environment ...` only when the environment is not cached.
- Each line is made one line and cut to 500 characters with `...`.
