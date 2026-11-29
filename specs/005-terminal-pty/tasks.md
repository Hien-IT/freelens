---
description: "Task list for spec 005: terminal"
---

# Tasks: Terminal

**Input**: Design documents from `specs/005-terminal-pty/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/,
quickstart.md

**Tests**: requested. FR-022 asks for core tests of each terminal's
environment against C15, the shells' arguments, the working directory, the
tokens with their refusals, the order and completeness of the data, and the
end of a shell on each event; SC-002 and SC-009 ask for them by name; and
research R17 maps the Electron build's tests of the area to core tests. In
each group, a test task comes before the code it tests.

**Organization**: the phases follow the implementation order of plan.md,
risk first, rather than the priority order of spec.md: the page's ground (the
styles and the clipboard in WKWebView) and the data path come first, because
every story rests on them; then the standalone terminal (User Story 3), the
lightest shell, measured for SC-006 before anything is built on the data
path; the cluster terminal (User Story 1); several terminals with the full
docks (User Story 2); the node terminal (User Story 4); the token channels'
type and the channel list (User Story 5); and the checks in the last phase.
Every phase ends with the cargo gates.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: can run in parallel (different files, no dependency on an
  unfinished task)
- **[Story]**: the user story of spec.md the task belongs to
- A task that changes existing code says why.

## Path Conventions

- `core/` is `freelens-tauri/src-tauri/`: `core/src/…`, `core/tests/…`.
- `pc/` is `packages/core/src/`, the Electron build.
- `ui/` is `freelens-tauri/ui/src/renderer/`, the Tauri build's own pages.
- **The cargo gates**: `cd freelens-tauri/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`.
- Every command runs from the repository root unless it starts with `cd`.
- No test, measurement or manual step reads the user's own `~/.kube`, data
  directory or startup files: each uses a temporary directory under
  `$TMPDIR`, `--data-dir`, a user store it writes itself with
  `syncKubeconfigEntries` set to the files it names, `KUBECONFIG=""`, and,
  where startup files matter, a `HOME` and `ZDOTDIR` of its own; every `kind`
  and `kubectl` command gets `--kubeconfig`.
- A test that needs a shell runs `/bin/zsh`, `/bin/bash` or `/bin/sh` with
  startup files of its own; fish is tested where `command -v fish` finds it
  and skipped, saying so, otherwise.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: record what the later checks compare against, and add the
dependencies of the plan's Technical Context.

- [x] T001 Record the baseline on the current commit, outside the repository, in the session's scratch directory: the commit hash, the names of the tests `cd freelens-tauri/src-tauri && cargo test -- --list` prints, and the summary of `pnpm test:unit` (test files and tests per project). Nothing is written in the repository. Why: FR-021 requires every existing test to pass unchanged, which T044 and T046 compare against. Done: commit `40bb4e4ce`, the state spec 011 ended in, whose figures were taken then: 614 cargo tests listed (612 pass, 2 ignored); `pnpm test:unit`: 593 test files passed, 7287 tests passed, 29 skipped.
- [x] T002 In `core/Cargo.toml`, add `portable-pty = "0.9.0"`; run `cd freelens-tauri/src-tauri && cargo build && cargo test`; list the packages `git diff core/Cargo.lock` adds and record them in research R1 of `specs/005-terminal-pty/research.md`, replacing the list there if it differs. Why: research R1. Done: `Cargo.lock` adds `cfg_aliases`, `downcast-rs`, `filedescriptor`, `nix`, `portable-pty`, `serial2`, `shared_library`, `shell-words` and `winreg`; research R1 now says so (`winapi` was already there).
- [x] T003 [P] In `freelens-tauri/package.json`, add `@xterm/xterm`, `@xterm/addon-fit` and `@xterm/addon-web-links` as `catalog:` dependencies; run `pnpm install` and check that `freelens-tauri/node_modules/@xterm/xterm` is the patched 6.0.0 of `pnpm-workspace.yaml`. Why: research R13. Done: the three resolve to the catalog's versions, `@xterm/xterm` to its patched 6.0.0.

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: prove the page's ground, and build the data path, the tokens and
the `Terminals` handle every kind of terminal uses.

**⚠️ CRITICAL**: no user story work can begin until this phase is complete.

- [x] T004 Prove the page's ground in the built Tauri application, as research R14 and R15 require before the dock is built: add `style-src 'self' 'unsafe-inline'` to `MAIN_CSP` and `CLUSTER_CSP` in `core/src/scheme.rs`, with a unit test of both headers; give the cluster frame's iframe `allow="clipboard-read; clipboard-write"` in `ui/catalog.ts`, changing the comment there that says it has none; draw an `@xterm/xterm` `Terminal` with `xterm.css` in a scratch element of the catalog page and of a cluster frame, and on a click call `navigator.clipboard.writeText` then `readText` in each. Build with `pnpm --filter @freelensapp/freelens-tauri tauri:build`, run it, and record in research R14 and R15 what WebKit did in each view (cells drawn at their size, clipboard written and read, or the error). Remove the scratch code. If the clipboard is refused in either view, add tasks after T012 for the two request channels and the macOS pasteboard of research R14's fallback before going on. Why: the CSP blocks xterm's style elements; the clipboard grant is unknown. Done: both policies carry the line, with a unit test; the frame has the `allow` attribute. In the built core, xterm drew an 80-column terminal in the catalog page and in a cluster frame (rows 17 px, screen 720 px, three style elements); both views are secure contexts with `navigator.clipboard`. The grant on a real click could not be scripted (System Events refused the click, `-25208`), so the fallback of research R14 is built anyway: the two clipboard channels in T014, their use when `navigator.clipboard` rejects in T030, and the real click in T041. The scratch code is removed.
- [x] T005 [P] Write the unit tests of the messaging additions of contracts/channels.md "Additions to messaging" in the `tests` module of `core/src/messaging/queues.rs`: after `send_appending_to` of key `k`, a `send_after` of `k` and a further `send_appending_to` of `k` reach the poll as three messages in that order; `send_after` with no waiting message appends; `appending_len` is 0 with none, the byte length of the waiting `text` while it waits, 0 again after a poll answers it, and 0 for a view without an open queue. Done: 3 cases in `core/src/messaging/queues.rs`.
- [x] T006 Add `Sender::send_after` and `Sender::appending_len` to `core/src/messaging/mod.rs`, with `Queues::push_after` and `Queues::appending_len` in `core/src/messaging/queues.rs`: `push_after` removes the key from `unsent` and then appends as `push_to` does. Make T005 pass; the existing messaging tests pass unchanged. Why: research R3; `push_appending` appends to a waiting message even when messages were queued after it. Done: the 36 messaging tests pass.
- [x] T007 [P] Write the unit tests of `core/src/terminal/session.rs`: the UTF-8 decoder keeps the bytes of a character split across reads (every split of a 2-, 3- and 4-byte character) and turns invalid bytes into U+FFFD; a pty of `/bin/sh -c` started at 80 × 30 reports `30 80` to `stty size` and `40 120` after a resize; written input reaches the shell in order; the exit code and a kill (`SIGHUP`) and a stop (`SIGTERM`) are reported; the reader stops while a given "waiting bytes" function reports over 1 MiB and resumes when it drops (data-model.md `Terminal.shell`, data-model.md "Output in flight"). Done: 6 cases in `core/src/terminal/session.rs`.
- [x] T008 Create `core/src/terminal/mod.rs` and `core/src/terminal/session.rs` with the single-line header, and add `pub mod terminal;` to `core/src/lib.rs`: a `Session` that opens a `portable-pty` pty of 80 × 30, spawns a command with a given environment and directory, runs the blocking reader thread of research R1 (64 KiB reads, the UTF-8 decoder, a callback per decoded chunk, the pause of research R3 checked every 20 ms) and a writer thread fed by a channel, and offers `write`, `resize`, `kill` (`SIGHUP`), `stop` (`SIGTERM`), the exit code (data-model.md `Terminal.shell`) and the last output (data-model.md `Terminal.last_output`). Make T007 pass. Done: the shell is ended by `ChildKiller::kill` (`SIGHUP`) or `SIGTERM` to its pid; an exit waits up to 200 ms for the reader to drain before it is reported.
- [x] T009 [P] Write the unit tests of `core/src/terminal/tokens.rs` for research R5 and data-model.md "Shell token" (data-model.md `Shell token.value`, `Shell token.scope`, `Shell token.id`, `Shell token.view`, `Shell token.minted_at`): a token is 172 base64 characters of 128 bytes, two tokens differ; it opens once for its scope, tab and view, and is spent by a mismatched check too; a token for another tab, scope or view, an empty one, an unknown one and one of the wrong length are refused; minting again for a tab replaces the earlier token; a token expires after 5 minutes (paused time); the 257th token drops the oldest. Port the cases of `pc/main/freelens-proxy/proxy-functions/shell-request-authenticator/shell-request-authenticator.test.ts` that apply (research R17). Done: 8 cases in `core/src/terminal/tokens.rs`.
- [x] T010 Create `core/src/terminal/tokens.rs` with the single-line header: `Tokens` with `mint(scope, id, view) -> String` and `check(scope, id, view, token) -> bool` (data-model.md `Shell token.value`, data-model.md `Shell token.scope`, data-model.md `Shell token.id`, data-model.md `Shell token.view`, data-model.md `Shell token.minted_at`), 128 bytes from `getrandom`, standard base64, a constant-time comparison, the bound and the expiry of research R5. Make T009 pass. Nothing logs a token. Done.
- [x] T011 [P] Write the unit tests of `core/src/terminal/status.rs`, porting `pc/main/shell-session/send-terminal-status.test.ts` (research R17): info and error lines, a line made one line, a line cut to 500 characters with `...`, the download line `Downloading kubectl v<v>  <pct>%  <bytes> / <total>` with and without a total and at zero, at most one every 200 ms (paused time), a phase or the end cancelling a waiting progress line, a problem sent as an error. Done: 9 cases in `core/src/terminal/status.rs`, with the Electron test's figures.
- [x] T012 Create `core/src/terminal/status.rs` with the single-line header: the status lines of contracts/environment.md "The status lines" as `terminal:server-message` payloads, and a `Progress` of spec 010 (`core/src/kube_tools/kubectl.rs`) that turns phases, downloads and problems into them. Make T011 pass. Done: `Reporter` and `KubectlStatus`, whose trailing progress line comes from a tokio timer, as es-toolkit's `throttle` sends it.
- [x] T013 Write `core/tests/terminal.rs`, channel part, on a core built with `freelens_tauri::register_core` from a temporary data directory and a catalog holding two clusters, as `core/tests/shell_env.rs` builds it, with `clusters.set_shell(ShellEnv::ready(…))` and a shell setting of `/bin/sh`: `app:standalone-shell-api` from the main window and `cluster:shell-api` from a cluster's own frame answer 172-character tokens; the refusals of contracts/channels.md "The token channels" (the main window asking a cluster's token, a frame asking another cluster's or the standalone one) with their error text; `terminal:open` with each refusal of contracts/channels.md "Opening" answering `Invalid shell request`; an open from the main window, then `terminal:client-message` `stdin` of `echo hi; exit 3\r`, giving `terminal:server-message` `stdout` with `hi` and the line `[Process exited with code 3]`, only to the main window's queue (data-model.md `Terminal.owner`); the same tab opened twice with two tokens resuming with `connected` and the last output (data-model.md `Terminal.scope`, data-model.md `Terminal.id`); `terminal:close` ending the shell within 2 s; a message for another view's terminal dropped; a terminal whose shell setting names a file that does not exist answering the status error `Failed to open the shell session: <error>` and being forgotten, while another terminal of the view keeps running (spec Edge Cases, research R7). These tests fail until T014. Done: 7 cases in `core/tests/terminal.rs`, a token in the log among them. Input sent before the terminal is ready is dropped, as the Electron build drops it while its shell is not running; the tests wait for the prompt, as the view holds its input.
- [x] T014 Complete `core/src/terminal/mod.rs`: `Terminals` with the registry of data-model.md "Terminal" keyed by `(scope, id)` (data-model.md `Terminal.scope`, data-model.md `Terminal.id`, data-model.md `Terminal.kind`, data-model.md `Terminal.owner`) and its states; `register(channels, …)` answering the two token channels and `terminal:open`, and listening on `terminal:client-message` and `terminal:close`, as contracts/channels.md says; output sent with `send_appending_to` under the key `terminal:<scope>:<id>` and `status` and `connected` with `send_after`; `stop_all()`; a placeholder shell of the shell setting, the core's environment and the home directory, which Phases 3 and 4 replace. Build `Terminals` in `build()` of `core/src/lib.rs` after `KubeTools`, add it to `Core`, and call `stop_all()` at `RunEvent::Exit` beside `disconnect_all` and `shell.stop()`. Make T013 pass. Why: research R12; the quit must end every shell. Done: with the clipboard channels of research R14's fallback; the shells of Phases 3 and 4 replaced the placeholder at once.
- [x] T015 Run the cargo gates. Done: run after T017, so that clippy saw no field unused: fmt, clippy and 657 cargo tests (2 ignored). The three exact policies of `core/tests/scheme.rs` now name `style-src` (research R15).

**Checkpoint**: a view can get a token, open a shell, type into it, see its output in order, and close it; the stories can start.

---

## Phase 3: User Story 3 - A standalone terminal (Priority: P3), first

**Goal**: the standalone terminal of the Electron build, with its shell, its
directory and its environment, in the catalog page's dock; and SC-006 measured
on it (FR-006 to FR-008, FR-014, FR-015).

**Independent Test**: User Story 3's test of spec.md: with a kubectl of the
user's own on `PATH`, a standalone terminal in each build prints the same
environment but for the variables of contracts/environment.md that name the
application, and `command -v kubectl` finds the user's (quickstart.md
section 2, `environment`).

- [x] T016 [P] [US3] Write the unit tests of `core/src/terminal/shell.rs`, standalone part, porting the macOS cases of `pc/main/shell-session/standalone-shell-session/technical.test.ts` (research R17): the arguments of contracts/environment.md "The shell" for zsh, bash, fish and another shell; the working directory rules with `HOME` missing or not a directory; the environment of contracts/environment.md "The environment" without a cluster: no `KUBECONFIG` change, no `KUBECACHEDIR`, no `FREELENS_PROXY_TOKEN`, `HTTPS_PROXY` from the application's setting only when set, the bundled binaries last on `PATH`, `NO_PROXY` starting `localhost,127.0.0.1`, `DEBUG` removed, and the terminal variables; the cache of data-model.md "Environment cache entry" (data-model.md `Environment cache entry.key`, data-model.md `Environment cache entry.base`): a miss waits and reports `Resolving shell environment ...`, a hit does not and refreshes in the background, a failed read reports its reason as an error and gives the shell sync's environment; a shell setting that names no file fails the open with `Failed to open the shell session: <error>`. Done: 8 cases in `core/src/terminal/shell.rs`, with the cluster's pure parts of T021.
- [x] T017 [US3] Create `core/src/terminal/shell.rs` with the single-line header: the shell, its arguments, its working directory and its environment of research R7 and R8 for a standalone terminal, with the cache of research R8 (data-model.md `Environment cache entry.key`, data-model.md `Environment cache entry.base`) over `ShellEnv::login_environment` and `KubeTools::without_cluster` and `KubeTools::environment`, and the status lines `Resolving shell environment ...` and `Starting shell ...`; `Terminals` uses it for `type: "standalone"`, replacing T014's placeholder. Make T016 pass. Done: the environment is cached composed, terminal variables included, as `getCachedShellEnv` caches it; `TERM_PROGRAM` is `Freelens`, the Electron build's name, which contracts/environment.md allows. A missing shell reports its environment's read (`Failed to spawn …`) before `Failed to open the shell session: …`, as the Electron build does.
- [x] T018 [US3] In `core/tests/terminal.rs`, add a standalone terminal of real zsh and bash with a `HOME` and `ZDOTDIR` of the test whose startup files export a variable and put a directory first on `PATH`: its shell starts as a login shell in that home, prints the variable, and `command -v kubectl` finds a fake `kubectl` of that directory before the bundled one; with none, the bundled one. Run the cargo gates. Done: real zsh and bash: the marker of the profile, the user's kubectl first, the home directory (zsh gives `/private/var` for `/var`), the bundled directory last on `PATH`; the cargo gates pass.
- [x] T019 [US3] Create `ui/terminal/` with the single-line header on each new file: `terminal.ts` (an xterm `Terminal` with the fit and web-links addons, `cursorBlink`, `cursorStyle: "bar"`, the status line drawing of research R13, `Connecting ...`, input held until ready, `stdin` and `resize` sent on `terminal:client-message`, `terminal:server-message` of its tab written to it) and `dock.ts` (one tab for now, opened with a token from `app:standalone-shell-api` or `cluster:shell-api` and `terminal:open`, closed with `terminal:close`), imported with `xterm.css` and a small `terminal.css` by `ui/catalog.ts`, which runs the standalone dock. Why: research R13; the catalog page runs the standalone dock (FR-001). Done: `ui/terminal/terminal.ts`, `dock.ts`, `terminal.css`, with `channels.ts`, `keys.ts` and `settings.ts` of T029; `ui/stylesheets.d.ts` declares the stylesheets the pages import; `ui/catalog.ts` runs the standalone dock. `pnpm type:check` passes.
- [x] T020 [US3] Add `Scenario::Terminal` (`--scenario=terminal`) to `core/src/options.rs` with a unit test beside the existing scenario tests, which stay as they are; write `ui/terminal/scenario.ts`, run by both pages under `scenario=terminal`, and `specs/005-terminal-pty/measure-terminal.mjs` with the single-line header, mode `speed` of research R16 for the standalone terminal: 200 typed characters each timed to its echo, and 10 MB of `base64` output timed to a marker, in both builds; the Electron build reached over CDP with a token from `ipcRenderer.invoke("app:standalone-shell-api", tabId)` and its own WebSocket, the token taken as it comes, a base64 string, or a `Uint8Array` turned into base64 until T036 changes the channel's type, the Tauri build's times marked through `/api/mark`. Run it and add the figures to a section "Terminal (spec 005)" of `specs/baseline.md`. If the 95th percentile of the echo is over 50 ms, or the 10 MB take more than twice the Electron build's time, stop: record the figures and where the time goes in research R3 before going on. Why: SC-006 rests on the data path every story uses. Done: `Scenario::Terminal` with `scenario_names_terminal`; `ui/terminal/scenario.ts`, forwarded to the frames; `measure-terminal.mjs speed`. Three runs each: echo p95 3.0 ms (Electron 1.6 ms), 10 MB in 0.10 s (Electron 0.51 s); SC-006 holds; figures in `specs/baseline.md`. The first run found that `ShellEnv` kept no value for a caller after the shell sync (`watch::Sender::send` stores nothing without a receiver), so a terminal opened after the sync waited forever; fixed with `send_replace`, test `the_environment_is_there_for_a_caller_that_comes_after_the_sync`.

**Checkpoint**: the standalone dock works in the catalog page, as fast as SC-006 asks; User Story 3 works.

---

## Phase 4: User Story 1 - A terminal for a cluster, ready to use (Priority: P1) 🎯 MVP

**Goal**: a cluster terminal whose kubectl and helm reach that cluster through
the application, with the user's shell setup, in the cluster frame's dock
(FR-006 to FR-009, FR-011, FR-013).

**Independent Test**: User Story 1's test of spec.md: the same cluster's
terminal in each build prints the same environment, working directory,
`kubectl get ns` and `helm list -A`, but for the variables of
contracts/environment.md that name the application (quickstart.md section 2,
`environment`).

- [x] T021 [P] [US1] Write the unit tests of `core/src/terminal/shell.rs`, cluster part, porting the macOS cases of `pc/main/shell-session/local-shell-session/technical.test.ts` (research R17): the arguments of zsh, bash (`--init-file`, and `--norc` when the scripts could not be written), fish (`--init-command` with `PATH`, `KUBECONFIG` and `KUBECACHEDIR`) and another shell; `terminalCWD` used when it is an existing directory, else the home rules; the environment for a cluster: every `kubeconfig` variable of any case removed, `KUBECONFIG`, `KUBECACHEDIR` and the secret of spec 010, the cluster's `httpsProxy`, the kube tools' `PATH` prefix and suffix, the terminal variables, and for zsh `OLD_ZDOTDIR`, `ZDOTDIR` and `DISABLE_AUTO_UPDATE`; the shell setting read at each open; the status lines of a cluster terminal in their order. Done: `a_cluster_bash_has_the_cluster_s_access_and_the_tools_around_the_user_s_path` and `a_cluster_zsh_reads_the_user_s_startup_files_from_the_init_scripts` in `core/tests/terminal.rs` check the environment, arguments, directory, status lines and the shell setting read at each open, with the pure parts in `shell.rs`.
- [x] T022 [P] [US1] Write the tests of the init scripts of research R9 in `core/tests/terminal.rs`: written with mode 0644 and the header `# freelens-initscript v4` into a given directory, written again at each open, as `writeInitScripts` writes them; run by real bash (`--init-file`) and zsh (`ZDOTDIR`) with startup files of the test that set `PATH` and `KUBECONFIG`: the shell ends with the kube tools' prefix first and suffix last, no repeated entry, the application's `KUBECONFIG` and `KUBECACHEDIR`, `localhost,127.0.0.1` first in `NO_PROXY`, and for zsh the user's `.zshenv`, `.zprofile`, `.zlogin` and `.zshrc` sourced and `OLD_ZDOTDIR` unset; a directory that cannot be written gives the error status of contracts/environment.md and the fallbacks. Done: the two tests of T021 run real bash and zsh with the init scripts; `init_scripts_that_cannot_be_written_leave_bash_without_them`; the scripts are rewritten at each open. The user's own repeated `PATH` entries stay, as in the Electron build; the tools' entries are there once.
- [x] T023 [US1] Complete `core/src/terminal/shell.rs` for cluster terminals: the arguments, directory and environment of research R7 and R8 with `KubeTools::for_cluster` and its `Progress` from `core/src/terminal/status.rs`, `KubeTools::proxy_kubeconfig`, the cluster's preferences read from the catalog's store entry as `core/src/kube_tools/mod.rs` reads them, the init scripts of research R9 ported from `pc/main/kubectl/kubectl.ts` `writeInitScripts` into the directory of the cluster's kubectl version, and the status lines `Starting cluster proxy ...` and `Checking kubectl v<v> ...`; `Terminals` uses it for a cluster's frame. Make T021 and T022 pass. Done: `cluster_plan` in `core/src/terminal/mod.rs`; the tests of T021 and T022 pass.
- [x] T024 [P] [US1] Write the test of the disconnect in `core/tests/terminal.rs`, against spec 009's fake API server: two terminals of a connected cluster and a standalone one; `deactivate-cluster` ends the cluster's two shells within 2 s and leaves the standalone one running; so does removing the cluster from the catalog. Done: `a_cluster_s_disconnect_or_removal_ends_its_terminals_only`.
- [x] T025 [US1] Add `Clusters::on_disconnected(Fn(&str))` to `core/src/cluster/mod.rs`, called from `ClusterBackend::disconnected` for the cluster that disconnected; `Terminals` listens and ends that cluster's terminals (data-model.md `Terminal.scope`). Make T024 pass; the cluster tests pass unchanged. Why: research R12; `Clusters` has no public disconnect listener. Done: `Clusters::on_disconnected`, called from `ClusterBackend::disconnected` after the watches end; `Terminals` ends the cluster's terminals.
- [x] T026 [US1] In `ui/cluster.ts`, run the dock of `ui/terminal/dock.ts` for the frame's own cluster with `cluster:shell-api`. Extend `measure-terminal.mjs` with mode `environment` of research R16 on the kind cluster: a cluster terminal and a standalone terminal in each build run `env -0 > "$FREELENS_MEASURE_DIR/<build>-<kind>.env"; kubectl get ns > …; helm list -A > …; pwd > …`, and the script compares them without the variables contracts/environment.md lets differ. Run it; record the result in `specs/baseline.md`. A difference stops here: record it with its cause in research R8 before going on. Run the cargo gates. Done: `ui/cluster.ts` runs the frame's dock; mode `environment`: the standalone and the cluster terminal of each build give the same environment, kubectl and helm output and directory. The first run found `PWD`: node-pty sets it to the directory it is given (`unixTerminal.js`), the core did not; `Session::spawn` sets it now, test `the_shell_keeps_the_working_directory_as_it_was_given`.

**Checkpoint**: a cluster terminal in the frame page runs kubectl and helm against its cluster, with the Electron build's environment; User Story 1 works.

---

## Phase 5: User Story 2 - Several terminals, resized, copied and pasted (Priority: P2)

**Goal**: several terminals of every kind at once, resized, copied and pasted,
following the user's font settings, surviving a reload and a view that does
not read (FR-002 to FR-005, FR-011, FR-012, FR-014).

**Independent Test**: User Story 2's test of spec.md (quickstart.md section 2,
`life`, and section 4).

- [x] T027 [P] [US2] Write the tests of the life of a terminal in `core/tests/terminal.rs`: five terminals across two clusters and the standalone scope, each with a command printing its own marker, each view getting only its own output; closing one ends only its shell; a view whose queue restarts (a new session) keeps its terminals running and resumes one with a new token, getting `connected` and the last output; a queue closed by 60 s without a poll (paused time) and then polled with the same session gets `connected` and the last output of each of its terminals (data-model.md `Terminal.last_output`); a command printing 5 MiB to a view that does not poll waits at 1 MiB (`appending_len`), and the whole output arrives in order once the view polls; `stop_all` leaves no shell running. Port the cases of `pc/main/shell-session/session-identity.test.ts` and `pc/main/start-main-application/runnables/clean-up-shell-sessions.test.ts` (research R17). Done: `five_terminals_each_reach_only_their_own_view_and_close_alone`, `a_view_that_does_not_poll_holds_its_output_and_then_gets_all_of_it_in_order`, `a_queue_closed_for_60_s_gets_connected_and_the_last_output_of_each_terminal`, `stop_all_leaves_no_shell_running`. The last output is the last read, as data-model.md says; an interactive shell ignores `SIGTERM` and ends when the application's exit closes its pty, as in the Electron build, so the `stop_all` test runs a command that does not.
- [x] T028 [US2] Complete `core/src/terminal/mod.rs` for what T027 checks: listen to `Sender::on_queue_event` and send `connected` and the last output of each terminal of a view whose queue reopens; keep terminals running when their owner's queue restarts or closes. Make T027 pass. Why: research R3 and R12. Done: the reopen handling of T018 holds what T027 checks; no change needed.
- [x] T029 [P] [US2] Create `ui/terminal/keys.ts` with the single-line header, porting the 7 entries of `pc/renderer/components/dock/terminal/terminal-key-mapping.ts` and its rules (keydown only, exact modifiers, Option+Backspace unmapped), with Cmd+K clearing and Ctrl+C with a selection not sent; and `ui/terminal/settings.ts`: the user store's `terminalConfig` and `terminalCopyOnSelect` read with `persistent-storage-initial-values` and followed with `store-sync-renderer:<conf path>`, the defaults of research R13, and the renderer's font files of `pc/features/terminal/renderer/fonts/*.ttf` loaded with `FontFace` from the page's assets. Done: `ui/terminal/keys.ts` and `ui/terminal/settings.ts`, written with T019.
- [x] T030 [US2] Complete `ui/terminal/dock.ts` and `ui/terminal/terminal.ts`: several tabs per dock (new, select, close), a tab's output kept while it is not selected, the fit on open, on the dock's `ResizeObserver` and on the window's resize debounced 250 ms, `resize` sent only when the size changed, the font family and size of `ui/terminal/settings.ts` applied to open terminals as they change, the keys of `ui/terminal/keys.ts`, Cmd+C and Cmd+V, copy on select and the secondary-click paste with `navigator.clipboard` (or the fallback channels if T004 added them), and a reload reopening each tab with a fresh token. Why: research R13 and R14. Done: in `ui/terminal/dock.ts` and `terminal.ts` with T019: tabs, fit, resize, fonts, keys, Cmd+C/V, copy on select, the secondary-click paste with the clipboard fallback, and the reload through the page's storage.
- [x] T031 [US2] Extend `measure-terminal.mjs` with mode `life` of research R16: five terminals across two clusters and the standalone dock; `stty size` within 1 s of a resize; a reload and 2 minutes without reading, the shell still running and its last output shown within 2 s; no shell process 5 s after a close, a disconnect and a quit. Run it; record the result in `specs/baseline.md`. Run the cargo gates. Done: mode `life`: in both builds five terminals open, the closed one ends at once and the other four run, `stty size` is right after 9 to 13 ms, a reloaded frame gets its last output after 2 ms (Electron 46 ms) from the same shell, a disconnect ends its cluster's shell alone, and a quit leaves no shell. The two minutes without reading are not measured in the page, which always polls; the core tests of T027 cover them.

**Checkpoint**: five terminals of every kind run apart, resize, copy and paste, survive a reload; User Story 2 works.

---

## Phase 6: User Story 4 - A terminal on a node (Priority: P4)

**Goal**: the node terminal's pod, wait, attach and removal (FR-010).

**Independent Test**: User Story 4's test of spec.md (quickstart.md section 3).

- [x] T032 [P] [US4] Write the node terminal's tests in `core/tests/terminal.rs` against spec 009's fake API server and a fake kubectl script that records its arguments and prints a prompt, porting `pc/main/shell-session/node-shell-session/technical.test.ts` (research R17): the pod of contracts/node-shell.md "The pod" for a Linux node, a Bottlerocket node and a Windows node, with `nodeShellImage` and `imagePullSecret` set and not set (data-model.md `Terminal.node`, data-model.md `Terminal.pod`); the status lines in order; a pod reported `Running` starting the attach with `attach -q -i -t -n kube-system <pod>`; a `Failed` pod giving its message or `<reason> (exit code N)`; 2 minutes without `Running` giving `Pod creation timed out` (paused time); the pod deleted on close at each stage, on failure, on the cluster's disconnect and at `stop_all`; a reload keeping the pod and the attach. Done: the unit tests of `core/src/terminal/node.rs` (the pod for Linux, Bottlerocket, Windows and an unknown node, the failure text, an API error's message) and `core/tests/terminal.rs`: the attach and its arguments, a reload keeping the pod, deletion on close, on failure, on refusal, on timeout, on disconnect and at `stop_all`.
- [x] T033 [US4] Create `core/src/terminal/node.rs` with the single-line header, as contracts/node-shell.md says (data-model.md `Terminal.node`, data-model.md `Terminal.pod`), through `Clusters::client` for the node, the pod's creation, its watch and its deletion, and the attach run in the pty with the kubectl of `KubeTools::kubectl_for` and the environment of a cluster terminal; `Terminals` uses it for `type: "node"`. Make T032 pass. Done: `core/src/terminal/node.rs` and `node_plan` in `mod.rs`; the pod is deleted through `Clusters::own_client`, which reaches the API server after a disconnect too, and `stop_all` waits up to 2 s for the deletions.
- [x] T033a [US4] Pass the upgrades of a tool through the access of spec 010 in `core/src/kube_tools/access.rs`, with the context's credentials and the `Upgrade` header, joining the tool's connection to the API server's on `101` until either ends or the cluster disconnects; a fake API server answer `Answer::Upgrade` in `core/tests/fake_api/mod.rs`; update `specs/010-main-kube-tools/contracts/access.md` and `data-model.md`. Why: research R11, found while implementing: `kubectl attach` is an upgrade, which the access refused. Done: tests `an_upgrade_reaches_the_api_server_with_the_context_s_credentials_and_joins_the_connections` and `an_upgrade_the_api_server_refuses_gets_its_answer`; the test that expected the refusal no longer sends an upgrade.
- [x] T034 [US4] In `ui/cluster.ts`, list the cluster's nodes through `/api-kube/api/v1/nodes` with a button per node that opens a node terminal in the frame's dock (`type: "node"`, `node`). On the kind cluster, run quickstart.md section 3 and record the result in `specs/baseline.md`. Run the cargo gates. Done: `ui/cluster.ts` lists the nodes with a node shell button each, opening a node terminal in the frame's dock. Quickstart.md section 3 runs in mode `life` of `measure-terminal.mjs`: each cluster frame opens a node terminal on the kind node, `hostname` names the node, and no `node-shell-*` pod is left; recorded in `specs/baseline.md`. It needed T033a.

**Checkpoint**: a node terminal runs on the kind node and leaves no pod; User Story 4 works.

---

## Phase 7: User Story 5 - The core answers the terminal's channels (Priority: P5)

**Goal**: the token channels typed as strings in both builds, every refusal
of FR-016 covered, and the channel list complete (FR-016 to FR-019).

**Independent Test**: User Story 5's test of spec.md: the tests of T009 and
T013 and the review of T038.

- [x] T035 [P] [US5] In the Electron build, change the tests first: `pc/main/freelens-proxy/proxy-functions/shell-request-authenticator/shell-request-authenticator.test.ts`, `pc/main/freelens-proxy/proxy-functions/shell-api-request.test.ts`, `pc/renderer/api/terminal-api.test.ts`, `pc/renderer/api/__tests__/create-standalone-terminal-api.test.ts` and any test of the two requesters, so that the channels answer a base64 `string` and the requesters still give `TerminalApi` a `Uint8Array` that round-trips, every existing assertion kept. `pc/main/freelens-proxy/freelens-proxy.test.ts` checks only the routing to the shell API, not the token's type (**Verified**, lines 1318-1370), and stays as it is. Run `pnpm test:unit`: they fail until T036. Done: `shell-request-authenticator.test.ts` asks the channels for base64 text and adds a check of its 128 bytes; `renderer/api/__tests__/request-shell-token.test.ts` checks that both requesters decode every byte value. They failed before T036.
- [x] T036 [US5] Change `pc/common/ipc/shell-token-channels.ts` to type both channels with `string`; make `cluster-shell-token-listener.injectable.ts` and `standalone-shell-token-listener.injectable.ts` under `pc/main/freelens-proxy/proxy-functions/shell-request-authenticator/` answer the minted bytes as standard base64; make `pc/renderer/api/request-cluster-shell-token.injectable.ts` and `request-standalone-shell-token.injectable.ts` decode the answer with `atob` into a `Uint8Array`. Make T035 pass; run `pnpm type:check`. Why: research R6; FR-017 without changing the extension API. Done: both channels typed `string`; the listeners answer `Buffer.from(token).toString("base64")`; the requesters decode with `atob`. The tests of T035 pass; `pnpm type:check` passes.
- [x] T037 [P] [US5] Update the section "terminal-pty (005)" of `specs/002-messaging-for-tauri/contracts/channel-list.md`: both token rows typed `[clusterId, tabId] → string` and `tabId → string` without `non-JSON`, answered by the core in 005 (`src/terminal/mod.rs`) for the sending view's own terminals only; the four channels of research R2 added with the columns the list requires; the sentence about the WebSocket kept for the Electron build (FR-019). Done: the section lists the two token channels as `string`, the four data channels and the two clipboard channels, each answered by `src/terminal/mod.rs`.
- [x] T038 [US5] Review SC-009: each channel of the section has a test of its answer in `core/tests/terminal.rs` (T013), and the tests of T009 and T013 show that no token opens a second terminal, a terminal of another tab or scope, or one from another view, and that no view gets another cluster's token; add what is missing. Run the cargo gates. Done: each channel of the section has a test of its answer in `core/tests/terminal.rs`; the clipboard channels got `the_clipboard_is_answered_only_for_a_view_with_a_running_terminal` and `the_clipboard_takes_and_gives_back_a_thousand_lines_unchanged`, which is `#[ignore]` because it writes the user's pasteboard (it saves and restores its text) and passed when run with `--ignored`. The token tests of T009 and T013 cover a second open, another tab, another scope, another view and another cluster's token.

**Checkpoint**: both builds carry the token as a string; the channel list is complete; User Story 5 holds.

---

## Phase 8: Polish & Cross-Cutting Concerns

**Purpose**: the remaining lists, the running application, the Electron build,
and the checks of the changed files.

- [x] T039 [P] Update `specs/004-cluster-frames`: the content security policies with `style-src 'self' 'unsafe-inline'` and the cluster frame's `allow="clipboard-read; clipboard-write"`, in the contract or research section that states them today, citing this feature (research R14, R15). Done: research R12 of spec 004 notes both changes; its contracts/frames-log.md and `ui/frames-check.ts` take the frame's `allow` of the clipboard as the one permission granted. A `--frames-check` run was not repeated.
- [x] T040 [P] Check the headers: every new file under `core/src/terminal/`, `core/tests/terminal.rs`, `ui/terminal/` and `specs/005-terminal-pty/measure-terminal.mjs` carries the single-line header, and no changed file gained the `OpenLens Authors` line. Done: every new file has the single-line header; no changed file gained the `OpenLens Authors` line.
- [ ] T041 Run quickstart.md section 4 in the Tauri build, with the Electron build of `main` as the control: copy and paste in each way (SC-005), five terminals (SC-003), the empty value, the missing field and the changes while open it lists. Record what differs in research R13 or R14.
- [x] T042 Review FR-022 and research R17: each row of R17's table has its core tests, and each FR of the spec a task that implements and tests it; add what is missing. Done: each row of R17 has its core tests; added `a_cluster_terminal_closed_while_it_starts_starts_no_shell_and_reports_nothing` (a close during a cluster terminal's start) and the environment of the node terminal's attach (the cache directory and the secret) in `a_node_terminal_attaches_to_its_pod_and_deletes_it_when_it_ends`. FR-001 to FR-022 each have their task and tests; FR-004's real copy and paste and FR-005's fonts in the window are left to T041.
- [x] T043 [P] Run `pnpm biome check` on the changed TypeScript, script and Markdown files and `trunk check` on every changed file. Done: `pnpm biome check` on the 34 changed TypeScript, CSS, script and Markdown files, and `trunk check` on all 54 changed files: no issues.
- [x] T044 Run the Electron build's checks: `pnpm build && pnpm type:check && pnpm test:unit && pnpm test:integration && pnpm knip:check`; compare `pnpm test:unit` with T001; check with `git diff --stat <the commit of T001> -- freelens packages` that the Electron build changed only the files of T035 and T036; and check that the `packages/extensions/dist/extension-api.d.ts` that `pnpm build` writes still declares `type RequestShellToken = (tabId: string) => Promise<Uint8Array>;` and the same `TerminalApi` as before (FR-020, FR-021, SC-010, Principle III). Done: `pnpm build`, `pnpm type:check`, `pnpm test:unit` (594 test files, 7290 tests passed, 29 skipped: T001's figures with the new test file and three new tests), `pnpm knip:check`, `pnpm build:app:dir` and `pnpm test:integration` (4 files passed, 5 tests; the KinD file skipped, as no `kind-kind` context is in the user's kubeconfig) all pass. `git diff --stat 40bb4e4ce -- freelens packages` shows only the files of T035 and T036, and the new test file of T035. The built `extension-api.d.ts` still declares `type RequestShellToken = (tabId: string) => Promise<Uint8Array>;`, and `terminal-api.ts` is unchanged.
- [ ] T045 Run the manual check of SC-010 in the Electron build of the branch and of `main`: opening, resizing, copying, pasting and closing terminals of each kind give the same result.
- [x] T046 Run the cargo gates; compare the test names with T001: every earlier test is still there. Done: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`: 688 tests listed, 685 pass, 3 ignored (two of earlier specs, and the pasteboard test of T038). Every name of T001's 614 is still there; 74 are new.

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: none; T002 before any Rust task, T003 before any page task.
- **Foundational (Phase 2)**: after Setup; T004 first; blocks every story.
- **US3 (Phase 3)**: after Phase 2.
- **US1 (Phase 4)**: after Phase 3, whose `shell.rs` and dock it extends.
- **US2 (Phase 5)**: after Phases 3 and 4, since its tests use both kinds.
- **US4 (Phase 6)**: after Phase 4, whose cluster environment the attach uses.
- **US5 (Phase 7)**: T035 to T037 any time after Phase 2; T038 after Phase 6.
- **Polish (Phase 8)**: after Phases 3 to 7.

### User Story Dependencies

- US3 needs only the foundation. US1 extends US3's shell composition with the
  cluster. US2 uses every kind. US4 uses US1's cluster environment. US5's
  Electron change is independent of the core; its review needs every
  terminal.

### Within Each Story

- Tests before the code they test; the module before its use by `Terminals`;
  the page after the core; the measurement last; the cargo gates last.

### Parallel Opportunities

- T003 beside T002.
- T005, T007, T009 and T011 together after T004.
- T016 beside the page work of T019's start.
- T021, T022 and T024 together.
- T027 and T029 together.
- T032 beside T035 to T037.
- T039, T040 and T043 together.

---

## Parallel Example: Phase 2

```text
Task: "T005 [P] unit tests of send_after and appending_len in core/src/messaging/queues.rs"
Task: "T007 [P] unit tests of the session in core/src/terminal/session.rs"
Task: "T009 [P] unit tests of the tokens in core/src/terminal/tokens.rs"
Task: "T011 [P] unit tests of the status lines in core/src/terminal/status.rs"
```

---

## Implementation Strategy

### MVP First

1. Phases 1 and 2: the dependencies, the page's ground, the data path.
2. Phase 3: the standalone terminal, measured.
3. Phase 4: the cluster terminal.
4. **Stop and validate**: User Story 1's independent test with the
   `environment` mode of the script.

### Incremental Delivery

1. The ground and the data path, proven with a standalone terminal.
2. The cluster terminal: the MVP.
3. Several terminals, the full docks, the life events.
4. The node terminal.
5. The token's type in the Electron build and the channel list.
6. The running application and the Electron build's checks.
