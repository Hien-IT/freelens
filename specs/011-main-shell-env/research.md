# Research: Main Shell Env

Phase 0 of [plan.md](./plan.md). Each item states the decision, why, and what
was set aside. **Verified** marks a fact read in the code of this repository
during planning; anything else is a decision of this plan.

## R1. Where the lookup lives and how it reaches the search path

**Decision**: A new file `src/foundation/terminal_shell.rs` holds the lookup
and registers `look-up-terminal-shell`. `build()` of `src/lib.rs` registers it
after `Clusters` exists, handing it a closure that returns
`clusters.shell()`. Each request calls the closure and awaits
`ShellEnv::vars()`, which returns the merged environment once the shell sync
has ended or given up, and takes its `PATH`.

- The core's shell sync is a `ShellEnv` kept in `Clusters` and set by
  `set_shell` in `run()` after `register_core`; until then `Clusters` holds
  `ShellEnv::ready(process_env())` (**Verified**, `src/cluster/mod.rs`,
  `src/lib.rs`). `set_shell` runs before the Tauri builder starts, so no view
  can send a request before the real one is in place.
- `ShellEnv::vars()` waits on a `watch` channel until the shell sync sends its
  result, which it does on success, on failure and at its 30 s limit
  (**Verified**). That is the wait of FR-005, with no new code.
- The merged environment holds the shell's `PATH` entries followed by the
  core's (`merge`, **Verified**), or the core's own environment after a
  failure: the search path of the spec.

**Rationale**: The lookup needs only the search path. Taking it through a
closure keeps `foundation` free of a dependency on `cluster`, and reading
`clusters.shell()` at each request follows the same handle the credential
plugins and the kube tools read (`src/kube_tools/mod.rs`, **Verified**).

**Alternatives considered**: Starting the shell sync before `register_core`
and passing the `ShellEnv` in, which moves code of spec 009 for no gain;
a module directory of its own (`src/shell_env/`), which is not worth it for
one file and one method; registering in `foundation::register`, which runs
before `Clusters` exists.

## R2. Choosing the shell

**Decision**: One function chooses the shell for the lookup, the terminal and
the shell sync: `shell_of(setting)` of `foundation/shell_env.rs`, which gains
`PTYSHELL` between `SHELL` and `zsh`. The lookup calls it with the text of the
request; `terminal_shell(&Preferences)` calls it with the saved setting.

- The Electron build's lookup takes `setting || loginShell || defaultShell`,
  its terminal `userShellSetting.get() || defaultShell` with
  `userShellSetting = state.shell || userInfo.shell`, and its shell sync
  `computeShellEnvironment(state.shell || userInfo.shell)`, which falls back
  to `defaultShell`. On macOS `defaultShell` is `SHELL`, else `PTYSHELL`, else
  `zsh` (**Verified**, `common/vars/main/default-shell.injectable.ts`,
  `features/shell-sync/main/compute-shell-environment.injectable.ts`,
  `main/kube-tools/get-user-shell.injectable.ts`). All three follow one rule.
- The core's `shell_of` today is the setting, the login shell, `SHELL`, then
  `zsh` (**Verified**), as `contracts/shell-sync.md` of spec 009 states it. It
  differs from the Electron build only when `SHELL` is empty and `PTYSHELL`
  is set, which happens when the application is started from one of its own
  terminals with `SHELL` cleared.
- The login shell is read with `getpwuid_r` at each call (`user_shell`,
  **Verified**), so FR-006 holds. An account without an entry gives `None` and
  falls through to `SHELL`, the difference the spec's edge cases accept.

**Rationale**: One rule in one place, the same as the Electron build's for all
three uses. Two near copies, one with `PTYSHELL` and one without, would let
the lookup name a shell that the shell sync never ran.

**Consequence**: The line "The shell" of `contracts/shell-sync.md` of spec 009
gains `PTYSHELL`, and the assumption of spec 011 that the shell sync's shell
"stays as spec 009 defines it" now reads that it follows the Electron build,
`PTYSHELL` included. The unit test `the_shell_is_the_setting_then_the_user_s`
gains the `PTYSHELL` case.

**Alternatives considered**: Leaving `shell_of` alone and writing a second
chooser for the lookup (two rules for one choice); reading `PTYSHELL` only in
the lookup (the answer would name a shell the terminal of spec 005 would not
start, since it uses the same chooser).

## R3. Finding the file

**Decision**: A port of `findUnixShellFile` (`main/shell-session/find-shell.ts`,
**Verified**), run as one blocking task with `tokio::task::spawn_blocking`:

- an empty shell has no file;
- a shell with a `/` is its own candidate, unchanged;
- otherwise each non-empty entry of the search path, in order, split on `:`,
  joined to the shell with a port of Node's `path.posix.join`, is a
  candidate, and the first one that qualifies is the file;
- a candidate qualifies when `std::fs::metadata` (which follows links, as
  Node's `stat` does) says it is a regular file and `libc::access(path,
  X_OK)` returns 0, as Node's `fs.access(path, X_OK)` calls `access(2)`.
  Any error disqualifies it.

`path.posix.join(dir, name)` is `normalize(dir + "/" + name)`: repeated `/`
collapsed, `.` segments dropped, `..` removing the segment before it (kept at
the start of a relative path, dropped at the root), an empty result made
`.`. The port has unit tests with the outputs Node gives for
`("/usr/bin", "zsh")`, `("/usr/bin/", "zsh")`, `("/usr//bin", "zsh")`,
`("/usr/./bin", "zsh")`, `("/usr/../bin", "zsh")`, `("/..", "zsh")`,
`(".", "zsh")`, `("bin", "zsh")` and `("../bin", "zsh")`, so that an entry such
as `.` gives the answer `zsh`, as in the Electron build.

Relative candidates are resolved against the core's working directory by the
system calls themselves, as Node resolves them against its own.

**Rationale**: The answer must be the same text as the Electron build's, which
`Path::join` alone does not give (it keeps `//`, `.` and `..`). One blocking
task is cheaper than one `tokio::fs` call per candidate, each of which is a
blocking task of its own, and the time of SC-002 is what matters.

**Alternatives considered**: `std::fs::canonicalize` (resolves links, so the
answer would name the target, against FR-003); the `which` crate (another
dependency, and it does not join as Node does); checking the mode bits
instead of `access(2)` (wrong for files the user reaches through a group or
an ACL).

## R4. The answer and the request

**Decision**: `RequestChannel<String, Lookup>` with
`Lookup { shell: String, #[serde(skip_serializing_if = "Option::is_none")] path: Option<String> }`,
answered for every view. The handler never fails: an unreadable candidate is
simply not found. A request whose value is not a string is refused by the
messaging layer as any request it cannot read (spec 002), before the
handler runs.

**Rationale**: `skip_serializing_if` gives `{ "shell": "elvish" }` with no
`path` member, the JSON the Electron build sends for `{ shell }`. The
Electron handler never rejects either (every `stat` error is caught,
**Verified**), apart from an account without an entry, which the spec
treats apart. The renderer always sends a string (`state.shell ?? ""`,
**Verified**, `terminal-shell-path.tsx`).

**Alternatives considered**: `Option<String>` for the request, so that `null`
reads as empty, as JavaScript's `||` would take it: no view sends `null`, and
the channel's type in the Electron build is `string`.

## R5. The environment of a login shell

**Decision**: A method `ShellEnv::login_environment(&self, shell: &str) ->
LoginEnvironment` in `foundation/shell_env.rs`, and a function
`terminal_shell(&Preferences) -> String` for the shell to give when the
caller has none. The method:

1. awaits `self.vars()` (the wait of FR-011), and takes as the base the
   core's own environment with the synced `PATH`, which the shell sync keeps
   beside its merged environment;
2. runs the existing private `compute(shell, &base, LIMIT, …)`, the function
   the shell sync runs: the same invocation, input, marks, parsing, failure
   texts, `setsid`, and reset of the three overrides to the base's values;
3. returns `{ shell, vars, error: None }` with the parsed environment as it
   is, without `merge`; or, on failure, `{ shell, vars: merged, error:
   Some(text) }`, the merged environment of `self.vars()`.

It logs nothing. Each call runs the shell again; reuse per shell is spec
005's.

- `compute-user-shell-environment.injectable.ts` returns `result.response ??
  process.env` and `error: result.error` (**Verified**). `result.response` is
  the shell's environment as `computeUnixShellEnvironment` parses it, with the
  overrides reset to `process.env`'s values; the merge, the `LANG` fix and
  the `PATH` union are done by `setup-shell` only (**Verified**). The shell
  is spawned with `processEnvInjectable` plus the overrides, and that
  injectable is the first `process.env` object, taken when the shell sync
  first runs. `setup-shell` changes its `PATH` in place to the union, then
  replaces `process.env` with a new merged object, which the injectable
  does not see (**Verified**, `features/shell-sync/main/env.injectable.ts`,
  `setup-shell.injectable.ts`). So a read starts the shell with the
  application's own environment and the synced `PATH`, without the shell
  sync's other variables or its `LANG`, and a failed read falls back to the
  merged `process.env`. The comparison of R8 found the difference first, as
  a `LANG` the Tauri build had and the Electron build had not.
- The Electron build gives the lookup's shell and the terminal's shell by the
  same rule (R2), so `terminal_shell` is `shell_of(preferences.shell)`.

**Rationale**: Everything the read needs already exists in the shell sync and
is tested there; the method adds the base and the fallback, a dozen lines.

**Alternatives considered**: A type of its own holding `Stores` so it can
choose the shell itself (more state for one call; the caller of spec 005 has
the preferences at hand); merging the result as the shell sync does (not what
the Electron build gives its terminals); caching per shell here (spec 005
owns it, FR-008 of spec 005).

## R6. Stopping the shells at quit and at the limit

**Decision**: The `group: Mutex<Option<i32>>` of `ShellEnv`'s inner state
becomes `groups: Mutex<HashSet<i32>>`. `compute` inserts the process group of
the shell it starts and removes it when the shell ends or is killed; `stop()`,
which `run()` calls at quit (**Verified**, `src/lib.rs`), kills every group in
the set. A shell past the limit is killed with `kill(-pgid, SIGKILL)` as now.

**Rationale**: A login shell read for a terminal runs in a session of its own
(`setsid`), so `kill_on_drop` reaches only the shell, not its children, and the
core must not leave a hung startup file's children behind when it quits. The
shell sync's own shell is one member of the set.

**Alternatives considered**: A `Mutex<Option<i32>>` per read, held by the
caller (the quit path would not know them); relying on `kill_on_drop` (misses
the children).

## R7. Measuring the lookup (SC-001, SC-002)

**Decision**: `specs/011-main-shell-env/measure-shell-env.mjs`, mode
`lookup`, runs each build five times with a data directory of its own whose
user store has no `shell` and an empty `syncKubeconfigEntries`, so that
neither build reads a kubeconfig, and sends the same seven texts in the same order
from the main window:

| Case        | Text                       | Expected on a stock Mac     |
| ----------- | -------------------------- | --------------------------- |
| default     | `""`                       | the login shell, found      |
| by name     | `zsh`                      | the first `zsh` on the PATH |
| by path     | `/bin/zsh`                 | `/bin/zsh`                  |
| not on PATH | `freelens-no-such-shell`   | no path                     |
| not exec    | `/etc/hosts`               | no path                     |
| directory   | `/usr/bin`                 | no path                     |
| missing     | `/nonexistent/freelens-sh` | no path                     |

The texts are constants of both the script and the page, so no fixture has to
reach the Tauri page. Per run: one request of the empty text first, which
waits for the shell sync in the core (FR-005) and is not timed; then each
text once, whose answer is recorded (SC-001); then 20 requests of each of the
first three, timed (SC-002).

- **Electron**: started and reached over CDP as `measure-kube-tools.mjs` of
  spec 010 does (its page on `https://renderer.freelens.app`), then
  `page.evaluate`, which calls
  `window.freelensViewBridge.ipcRenderer.invoke("look-up-terminal-shell",
  text)`, the call the renderer's `requestFromChannel` makes
  (**Verified**, `freelens/src/preload/index.ts`,
  `messaging-for-renderer/.../invoke-ipc.injectable.ts`), timed with
  `performance.timeOrigin + performance.now()` around it.
- **Tauri**: `--scenario=shell-lookup` makes the main window page
  (`freelens-tauri/ui/src/renderer/catalog.ts`) send the same requests through
  its own `requestFromChannel`, which posts to `/ipc/request`, timing each on
  the same clock. The page keeps the times and answers in memory and posts
  its marks through `/api/mark` only after the last request, so that no mark
  request runs during a timed one. `/api/mark` takes names of 1 to 40
  characters of `[a-z0-9-]` (**Verified**, `src/scheme.rs`), so the marks
  are:

  | Mark                        | Meaning                                                    |
  | --------------------------- | ---------------------------------------------------------- |
  | `sl-r-<k>-<digest>-<clock>` | the answer to text `k` (1 to 7, in the order of the table) |
  | `sl-<c>-<nn>-u<us>-<clock>` | request `nn` (00 to 19) of case `c` took `<us>` µs         |
  | `sl-done-<clock>`           | the scenario has ended                                     |

  `c` is `d`, `n` or `p` for the default shell, by name and by path, and
  `<clock>` the 13-digit wall clock. A request is timed in microseconds from
  `performance.now()` before and after it, not from two wall clock marks,
  because a lookup can take less than the millisecond a wall clock mark
  carries; the Electron build's requests are timed the same way. `<digest>` is FNV-1a 32-bit, as 8
  lowercase hex digits, over the UTF-8 bytes of
  `JSON.stringify([answer.shell, answer.path ?? null, Object.keys(answer).sort()])`,
  so that a `path` member that is absent, `null` or empty gives different
  digests. The script computes the same digest from the Electron build's
  answer with the same function; on a difference it prints the Electron
  answer and both digests, and the core's tests of the case give the detail.

The median of each case and build, over the 100 times of five runs of 20,
goes into `specs/baseline.md`.

**Rationale**: Both builds are timed at the same layer, the renderer's request
call, on the wall clock of the machine, as spec 010 times its applies. The
cases cover every branch of R3 with paths every Mac has, and the first
untimed request keeps the shell sync out of SC-002 in both builds, since the
Electron build opens its window only after the shell sync
(**Verified**, `start-application.injectable.ts`). The digest keeps every
answer within the 40 characters of a mark without a route of its own, and a
non-cryptographic hash needs no secure context in the page.

**Measured**: in five runs with nothing else running, the medians of the
Electron build are 0.1, 0.2 and 0.1 ms for the default shell, `zsh` and
`/bin/zsh` (means 0.072, 0.219 and 0.106 ms), and those of the Tauri build
under 1 ms (means 0.200, 0.190 and 0.160 ms): WebKit's `performance.now()`
counts whole milliseconds, so most Tauri samples read 0 and only the mean
estimates the time. The core's own work per lookup, `lookup_handler_time` in a
release build, is 25, 28 and 12 µs; the rest of the Tauri time is the round
trip of spec 002's messaging, which its Answer times put at about 1 ms for
1 KB with a debug core. A first run while `pnpm test:unit` ran beside it read
about 2 ms per Tauri lookup and is not used. SC-002 was therefore held to the
core's own work against the Electron build's end-to-end median, with both
end-to-end figures recorded (spec.md, Clarifications).

**Alternatives considered**: An answer's JSON in base64url (uppercase and `_`
are not mark characters, and most answers pass 40 characters); a route of the
core for the scenario's answers (core code for a measurement only); SHA-256
through `crypto.subtle` (needs a secure context, which a page of the custom
scheme may not be); timing the hint in the Electron build's
preferences (the Tauri build has no such page, and rendering would be in the
time); a cargo benchmark of the handler (leaves out the messaging, which is
most of the time and differs between the builds); fixtures in a temporary
directory (would need a way to pass paths to the Tauri page).

## R8. Comparing the environment of a login shell (SC-006, SC-007)

**Decision**: The same script, mode `environment`, and a core flag
`--shell-env-dump=<path>`, beside the existing `--catalog-dump` and
`--messages-dump`: once the shell sync has ended, the core reads the
environment of a login shell of the terminal's shell, composes it as
`KubeTools` composes a tool's environment without a cluster (spec 010, R9),
and writes `{ shell, environment, error }` as JSON to the path, once.

- The Electron build's comparable value is
  `FreelensExtensionApi.Main.Shell.getEnvironment()` without a cluster,
  read in the main process through Playwright's `_electron.launch` and
  `app.evaluate`, as `extensions.tests.ts` reads it with the helpers of
  `freelens/integration/helpers` (**Verified**): the first call computes the environment of a login shell of
  the terminal's shell and composes it with the tools without a cluster, and
  a failure is logged as `[KUBE-TOOLS]: using Freelens' own environment for
  extensions: <error>` (**Verified**,
  `main/kube-tools/kube-tools-for-extensions.injectable.ts`).
- Fixtures: a directory used as `HOME` and `ZDOTDIR`, whose `.zshenv`,
  `.zprofile`, `.bash_profile` and `.config/fish/config.fish` export
  `FREELENS_SC006=<shell>` and a fake token, and put a fixture directory
  first on `PATH`; scripts that exit 1, print nothing between marks, or sleep
  past the limit; and a path that does not exist. The user store of each run
  sets `shell` to the case and `syncKubeconfigEntries` to `[]`, and both
  builds start with `KUBECONFIG=""`: changing `HOME` alone is not relied on to
  keep them from the user's kubeconfig. Both builds start with the same
  environment from the script, and neither reads the user's own startup files
  or `~/.kube`.
- The comparison drops what names the application itself: the `PATH` entries
  of its bundled and downloaded binaries, and variables whose names or values
  contain the application's bundle path or process id. Everything else must be
  equal. The reasons are compared as text after the `[KUBE-TOOLS]` prefix; the
  hung case also checks that no process of the fixture script is left 2 s
  after the limit.
- SC-007: after the runs, the Tauri log and the data directory are searched
  for the fake token and for `FREELENS_SC006`, and must not contain them; the
  dump file is written outside the data directory and removed by the script.

**Rationale**: The extension API is the one place the Electron build exposes
this value to a script, and it composes exactly as `KubeTools` does, so the
comparison checks the base this feature gives and nothing else changes. The
dump flag follows the two existing dump flags: it writes only when the person
starting the application asks for it, and only to the path they give.

**Alternatives considered**: Comparing the raw environments (the Electron
build does not expose its raw value without code in its main side, which
FR-014 forbids changing); a channel to ask the core for the environment (a
view would then reach the user's secrets, which no view needs before spec
005); comparing in cargo tests only (cannot reproduce the Electron build's
base environment).

## R9. The existing tests, and the tests of the core

**Decision**: The seven cases "on macOS and Linux" of
`look-up-terminal-shell.test.ts` (**Verified**) become unit tests of
`terminal_shell.rs` with real files in a temporary directory (`chmod` for the
executable bit, a directory, a file without the bit) and the chooser given
its login shell and environment as values:

| Electron case                                        | Core test                                 |
| ---------------------------------------------------- | ----------------------------------------- |
| finds a shell given by name on the PATH              | `a_name_is_found_on_the_search_path`      |
| finds a shell given by its path                      | `a_path_is_its_own_file`                  |
| does not find a file that cannot be executed         | `a_file_without_execute_is_not_found`     |
| does not find a directory with the name of the shell | `a_directory_is_not_found`                |
| does not find a shell that no directory of PATH has  | `a_name_off_the_search_path_is_not_found` |
| looks up the login shell, not SHELL, when empty      | `the_empty_text_is_the_login_shell`       |
| looks up the default shell when the account has none | `the_empty_text_without_a_login_shell`    |

Added for the surroundings: the join of R3; empty and repeated search path
entries; a symbolic link named in the answer; spaces and `~` taken as they
are; `PTYSHELL` and `zsh` as the last fallbacks; the JSON without `path`;
the channel answered from the main window and from a cluster frame
(`tests/shell_env.rs`, through the messaging routes of a core built with
`register_core`, as `tests/cluster.rs` builds it, since the channel is
registered after `Clusters`); a request that waits for a shell sync still running
(`ShellEnv::start_with` with a slow script).

`tests/shell_env.rs` gains the environment of a login shell: a script shell
whose startup prints a variable and a `PATH` gets them back unmerged; the
spawn, exit, blocked and timeout failures give the base and the shell sync's
texts; a hung shell's children are gone after the limit and after `stop()`;
two reads run the shell twice; the waiting on the shell sync; nothing of the
environment in the log.

**Rationale**: Real files exercise `metadata` and `access(2)` as they run;
faking them would test the fake. The integration tests already run scripts
as shells (**Verified**, `tests/shell_env.rs`).

## R10. What does not change

- The Electron build: no file changes (FR-014, FR-015). The renderer's
  `terminal-shell-path.tsx` and its test stay as they are.
- `shell-sync-failed-channel` stays with spec 009.
- No Tauri command, capability or dependency is added: `libc`, `tokio`,
  `serde` and `uuid` are in `Cargo.toml` already (**Verified**).
- The rows of the channel list: the main-shell-env row gains "answered by the
  core in 011 (`src/foundation/terminal_shell.rs`)" (FR-012).
