# Contract: The Environment of a Login Shell

FR-009 to FR-011; research R5, R6 and R8. For the terminals of spec 005, in
`src/foundation/shell_env.rs`. No view reaches it.

## API

```rust
/// The shell a terminal starts now: the saved setting, else the user's
/// default shell (the chooser of the lookup).
pub fn terminal_shell(preferences: &Preferences) -> String;

pub struct LoginEnvironment {
    pub shell: String,
    pub vars: Arc<Env>,
    /// The shell sync's failure text when `vars` is the shell sync's
    /// environment.
    pub error: Option<String>,
}

impl ShellEnv {
    /// Reads the environment of a login shell of `shell`, anew.
    pub async fn login_environment(&self, shell: &str) -> LoginEnvironment;
}
```

The caller reaches the handle as the other areas do, through
`Clusters::shell()`.

## Behaviour

1. Waits for the shell sync to end (at most its 30 s limit), and takes as
   the base the core's own environment with the `PATH` the shell sync left:
   the shell's entries then the core's, or the core's own `PATH` when the
   shell sync failed. The shell sync's other variables and its `LANG` are
   not in it, as they are not in the first `process.env` object of the
   Electron build, which its reads start the shell with.
2. Runs `shell` exactly as the shell sync runs it (`contracts/shell-sync.md`
   of spec 009): the same arguments and input for its kind, the marks, a new
   session and process group, the base plus the three overrides as its
   environment, the shell sync's limit: 30 s, or in tests the limit
   `ShellEnv::start_with` was given.
3. On success: the parsed environment, the three overrides given back the
   base's values or removed, **not** merged into the base. `error` is `None`.
4. On failure: `vars` is the shell sync's merged environment
   (`ShellEnv::vars()`), as the Electron build falls back to its replaced
   `process.env`, and `error` the shell sync's text for the failure:

| Situation                                      | `error` begins with                                                        |
| ---------------------------------------------- | -------------------------------------------------------------------------- |
| the shell cannot start                         | `Failed to spawn <shell>: `                                                |
| it exits with a code other than 0, or a signal | `Shell did not exit successfully: `                                        |
| no marks in its output                         | `Something has blocked the shell from producing the environment variables` |
| the limit passes                               | `Resolving shell environment is taking very long.`                         |

A shell past the limit is killed with its process group. `ShellEnv::stop()`,
called at quit, kills the process group of every shell still being read.

## What it does not do

It logs neither the environment, nor the shell's output, nor `error` (the
caller decides). It keeps nothing: two calls run the shell twice.

## The dump flag

`--shell-env-dump=<path>`: once the shell sync has ended, the core calls
`login_environment(terminal_shell(..))`, composes `vars` with
`KubeTools::environment` for the tools without a cluster and the
application's HTTPS proxy setting, and writes, once:

```json
{ "shell": "/bin/zsh", "environment": { "PATH": "…" }, "error": null }
```

For the measurement of SC-006 only. The path is resolved against the working
directory, as the other dump flags' are; an empty value is refused at start.
