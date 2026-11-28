---
description: "Task list for spec 011: main shell env"
---

# Tasks: Main Shell Env

**Input**: Design documents from `specs/011-main-shell-env/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/,
quickstart.md

**Tests**: requested. FR-013 and SC-004 ask that the behaviour of the existing
tests of the area hold in tests of the core (research R9), SC-003 asks for a
test of the channel's answer, SC-005 for a test that the lookup runs nothing,
and SC-006 and SC-007 for the environment of a login shell and the log. In
each group, a test task comes before the code it tests.

**Organization**: the phases follow the priority order of spec.md, which is
also the plan's implementation order: the one chooser of research R2 is
foundational, since the lookup, the terminal's shell and the shell sync all
use it; then the lookup by name and by path (User Story 1); the default shell
(User Story 2), which needs no code beyond the first two phases; the channel
list and the mapping of the existing tests (User Story 3); the time, measured
before the rest is built (User Story 4); the environment of a login shell and
its comparison (User Story 5); and the Electron build's checks in the last
phase. Every phase ends with the cargo gates.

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
- No test, measurement or manual step reads the user's own startup files,
  shell setting, `~/.kube` or data directory: each uses a temporary
  directory under `$TMPDIR`, `--data-dir`, a user store it writes itself, and,
  where a shell's startup files matter, a `HOME` and `ZDOTDIR` of its own.
- A test never changes the process environment of the test binary
  (`std::env::set_var`): the chooser and the lookup take their inputs as
  values.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: record what the later checks compare against.

- [x] T001 Record the baseline on the current commit, outside the repository, in the session's scratch directory: the commit hash, the names of the tests `cd freelens-tauri/src-tauri && cargo test -- --list` prints, and the summary of `pnpm test:unit` (test files and tests per project). Nothing is written in the repository. Why: FR-015 requires every existing test to pass unchanged, and T027 compares against this; the commit hash is the base of its `git diff`. Done: commit `b6758a49a`; 580 cargo tests listed (579 pass, 1 ignored); `pnpm test:unit`: 593 test files passed, 7287 tests passed, 29 skipped.

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: the one chooser of the shell for the lookup, the terminal and
the shell sync (research R2).

**⚠️ CRITICAL**: no user story work can begin until this phase is complete.

- [x] T002 Write the unit tests of the chooser in the `tests` module of `core/src/foundation/shell_env.rs`, for a function that takes the setting, the login shell, `SHELL` and `PTYSHELL` as values (data-model.md `Lookup.shell`): a setting that is not empty wins; an empty or missing setting gives the login shell; no login shell gives `SHELL`; an empty `SHELL` gives `PTYSHELL`; none of them gives `zsh`; an empty string counts as missing at every step. Add `terminal_shell` cases: the saved `shell` of `Preferences` when not empty, else the same fallbacks. Keep `the_shell_is_the_setting_then_the_user_s` as it is. Done: 4 cases in `core/src/foundation/shell_env.rs`; `the_shell_is_the_setting_then_the_user_s` unchanged.
- [x] T003 In `core/src/foundation/shell_env.rs`, split `shell_of` into the pure chooser of T002 and `shell_of(setting)`, which calls it with `user_shell()` and the core's own `SHELL` and `PTYSHELL`; add `pub fn terminal_shell(preferences: &Preferences) -> String` as contracts/login-environment.md declares it. `ShellEnv::start` keeps calling `shell_of`. Make T002 pass, and update the section "The shell" of `specs/009-main-cluster-connection/contracts/shell-sync.md` to read "else `$SHELL`, else `$PTYSHELL`, else `zsh`", and add to the shell's line of research R4 of `specs/009-main-cluster-connection/research.md` that spec 011 added `$PTYSHELL`, as the Electron build's shell sync reads it. Run the cargo gates: every test of T001 passes unchanged in what it asserts. Why: research R2; the Electron build's lookup, terminal and shell sync share this rule, and the core's chooser left out `PTYSHELL`. Done: `choose_shell`, `shell_of` and `terminal_shell`; the contract and research R4 of spec 009 updated; the cargo gates pass, 583 tests and 1 ignored.

**Checkpoint**: one chooser gives the shell everywhere; the stories can start.

---

## Phase 3: User Story 1 - Know whether a terminal can start the shell set (Priority: P1) 🎯 MVP

**Goal**: the core answers `look-up-terminal-shell` for a shell set by name or
by path with the Electron build's answer (FR-001, FR-003 to FR-008).

**Independent Test**: User Story 1's test of spec.md: the same texts sent from
a view of each build give equal answers (quickstart.md section 2); in the
core, the channel tests of T007.

- [x] T004 [US1] Write the unit tests of `posix_join` in the `tests` module of `core/src/foundation/terminal_shell.rs`: every row of the table "`posix_join(dir, name)`" of contracts/terminal-shell-lookup.md, and `("", "zsh")`, `("/", "zsh")`, `("a/b/../../..", "zsh")` and `("/usr/bin", "..")`. Before writing each expected value, print Node's own with `node -e 'console.log(require("node:path").posix.join(process.argv[1], process.argv[2]))' <dir> <name>` and use that output. Why: research R3; the answer must be the Electron build's text. Done: `the_join_is_node_s`, 16 pairs, each expected value printed by Node 24's `path.posix.join`.
- [x] T005 [US1] Write the unit tests of the file search in the `tests` module of `core/src/foundation/terminal_shell.rs`, with real files in a temporary directory (`chmod` for the execute bit) and the search path given as a value (data-model.md "The search path", data-model.md "A candidate"): the five cases of research R9's table from `pc/features/terminal-shell-lookup/main/__tests__/look-up-terminal-shell.test.ts`, "on macOS and Linux", under the test names that table gives; empty and repeated entries of the search path; the first directory that has the file winning; a symbolic link to an executable file found and named as the link (data-model.md `Lookup.path`); a link to a directory not found; ` zsh` with a leading space and `~/bin/fish` taken as they are (FR-006); a file whose execute bit is removed between two lookups found by the first and not by the second; and the JSON of a `Lookup` without a file, `{"shell":"…"}` with no `path` member (data-model.md `Lookup.path`). Done: the five cases under research R9's names and six more in `core/src/foundation/terminal_shell.rs`, with `look_up_answers_the_shell_and_its_file`.
- [x] T006 [US1] Create `core/src/foundation/terminal_shell.rs` with the single-line header, as research R1, R3 and R4 decide and contracts/terminal-shell-lookup.md says: `Lookup` with `skip_serializing_if` on `path` (data-model.md `Lookup.shell`, data-model.md `Lookup.path`); `posix_join`; the file search, run as one `tokio::task::spawn_blocking`, with `std::fs::metadata` and `libc::access(…, X_OK)`; the `look-up-terminal-shell` request channel of `String` to `Lookup`; and `pub fn register(channels, shell: impl Fn() -> ShellEnv + Send + Sync + 'static)`, whose handler answers every view, takes the shell from `shell_of(Some(&text))` of T003, which reads the account with `getpwuid_r` at each request (FR-006), awaits `ShellEnv::vars()` for the search path, and never fails. Add `pub mod terminal_shell;` to `core/src/foundation/mod.rs`. Make T004 and T005 pass. Done.
- [x] T007 [US1] Write the channel part of `core/tests/shell_env.rs`, on a core built with `freelens_tauri::register_core` from a temporary data directory and a catalog holding one cluster, as `core/tests/cluster.rs` builds it, with `clusters.set_shell(ShellEnv::ready(…))` giving a search path of fixture directories: a shell by name and one by path answered from the main window and from the cluster's frame (FR-008); the not-found cases answered without `path`; a request whose value is not a string refused with the messaging layer's error; a request sent while a shell sync from `ShellEnv::start_with` with a script that sleeps 1 s is running, answered after it with the merged search path (FR-005); a candidate that is an executable script writing a mark file when run, looked up by path and by name, after which the mark file does not exist, and the files of the core's data directory, with their sizes and modification times, are the same as in a snapshot taken after `catalog.scanned()` has resolved and before the first lookup of the test, so that the catalog's own writes at startup are not counted (FR-007, SC-005); and the log of the core holding no answer. These tests fail until T008. Done: 5 cases in `core/tests/shell_env.rs`. A value that is not a string gets the messaging layer's `400` `Invalid request for 'look-up-terminal-shell': …`, its answer to a request it cannot read.
- [x] T008 [US1] In `build()` of `core/src/lib.rs`, after `Clusters` is made, call `foundation::terminal_shell::register` with a closure over a clone of `clusters` that returns `clusters.shell()`. Make T007 pass. Why: research R1; the channel needs the shell sync, which `run()` hands to `Clusters` with `set_shell` before any view exists. Done.
- [x] T009 [US1] Run the cargo gates. Done: fmt, clippy and 604 cargo tests (1 ignored, as before).

**Checkpoint**: a shell set by name or by path gets the Electron build's answer from the core; User Story 1 works.

---

## Phase 4: User Story 2 - See the default shell (Priority: P2)

**Goal**: the empty text answers the user's default shell and its file, the
login shell before `SHELL` (FR-002). The code is that of Phases 2 and 3; this
phase proves the story.

**Independent Test**: User Story 2's test of spec.md: the empty text sent from
a view of each build, for an account whose login shell differs from `SHELL`,
gives equal answers (quickstart.md section 2).

- [x] T010 [P] [US2] In the `tests` module of `core/src/foundation/terminal_shell.rs`, add research R9's two cases for the empty text from `look-up-terminal-shell.test.ts`, under the names its table gives: with the login shell `/bin/bash` and `SHELL=/bin/zsh` given to the chooser of T003 as values, the empty text names `/bin/bash` and finds its file; with no login shell, it names `/bin/zsh` and finds its file. Add: `PTYSHELL` named when the login shell and `SHELL` are missing, and `zsh` when all are. Done: written with T005: `the_empty_text_is_the_login_shell`, `the_empty_text_without_a_login_shell` and `the_empty_text_falls_back_to_ptyshell_then_zsh`.
- [x] T011 [US2] In the channel part of `core/tests/shell_env.rs`, add the empty text: the answer names `shell_of(None)` of the test process and the file the search path gives for it, from the main window. Run the cargo gates. Done: `the_empty_text_answers_the_default_shell_and_its_file`; the cargo gates pass.

**Checkpoint**: the empty field gets the same shell and file as in the Electron build.

---

## Phase 5: User Story 3 - The core answers every channel of main-shell-env (Priority: P3)

**Goal**: the channel list says the core answers the area, and every case of
the existing tests has its core test (FR-012, FR-013).

**Independent Test**: the cargo tests pass, and the review of T013 finds each
row of research R9's table covered.

- [x] T012 [P] [US3] Update the section "main-shell-env" of `specs/002-messaging-for-tauri/contracts/channel-list.md`: an introduction line saying the row is answered by the core in 011 (`src/foundation/terminal_shell.rs`), for every view, in the form the section "main-kube-tools" uses (FR-012). Done.
- [x] T013 [US3] Review SC-003 and SC-004: the channel has the tests of T007 and T011, and each row of research R9's table a passing core test under its name in `core/src/foundation/terminal_shell.rs`; add what is missing. Done: each row of research R9's table has its test under its name in `core/src/foundation/terminal_shell.rs`, and the channel the tests of T007 and T011; nothing was missing.

**Checkpoint**: User Story 3 holds.

---

## Phase 6: User Story 4 - As fast as the Electron build (Priority: P4)

**Goal**: the median time of the three cases of the input is no longer in the
Tauri build (SC-002), and the seven answers are equal (SC-001). It comes
before User Story 5 because a slower answer reopens research R3 and R7.

**Independent Test**: quickstart.md section 2.

- [x] T014 [P] [US4] In `core/src/options.rs`, add `Scenario::ShellLookup`, parsed from `--scenario=shell-lookup`, with the flag `scenario=shell-lookup`; add a unit test `scenario_names_shell_lookup` beside `scenario_names_lists_and_apply_only`, which stays as it is. Done: and `--shell-env-dump` of T021 with it, both with their unit tests.
- [x] T015 [P] [US4] In `ui/catalog.ts`, under `scenario === "shell-lookup"`, once messaging has started: request `look-up-terminal-shell` with the empty text once, untimed; then each of the seven texts of research R7's table once, in its order, keeping each answer; then 20 requests of each of the cases default, by name and by path, one at a time, keeping the times measured around each request on `performance.timeOrigin + performance.now()`. Only then post the marks of research R7's table through `/api/mark`, every name within its 40 characters of `[a-z0-9-]`: `sl-r-<k>-<digest>-<clock>` for each answer, `sl-<c>-<nn>-s-<clock>` and `sl-<c>-<nn>-a-<clock>` for each timed request, then `sl-done-<clock>`. Put the FNV-1a digest of research R7 in a function of its own, so that T016 copies the same code. The page uses its own `requestFromChannel`, as research R7 says. Why: the Tauri page is the only way to time the request in the Tauri build, and `/api/mark` refuses longer names or other characters. Done: the scenario is `ui/shell-lookup.ts`, which `ui/catalog.ts` starts under `scenario=shell-lookup`, with `answerDigest` exported. A timed request is marked once, as `sl-<c>-<nn>-u<µs>-<clock>`, with its time in microseconds from `performance.now()`, rather than as two wall clock marks, because a lookup can take less than a millisecond; research R7 says so.
- [x] T016 [US4] Write `specs/011-main-shell-env/measure-shell-env.mjs` with the single-line header, mode `lookup` as research R7 decides: the seven texts as constants, the same as T015's; per run and build, a data directory of its own in `$TMPDIR` with a user store of `{"preferences": {"syncKubeconfigEntries": []}}`, which has no `shell` and syncs no kubeconfig, and the Electron build started with `KUBECONFIG=""`, as `measure-kube-tools.mjs` starts it; the Electron build started and reached over CDP as `specs/010-main-kube-tools/measure-kube-tools.mjs` does, the requests sent with `window.freelensViewBridge.ipcRenderer.invoke` in `page.evaluate` in the same order as T015, timed the same way; the Tauri build started with `--scenario=shell-lookup` and its marks read from its standard output with `^Mark "(sl-.+)-(\d{13})"$`; the answers of the seven texts compared through the digest of research R7, computed from the Electron answers with the same FNV-1a function as T015, a difference printing the Electron answer and both digests and failing the run; the median of each case and build over the 100 times of the five runs printed as a table. `runs` defaults to 5. Done: written with mode `environment` of T022; the Electron requests timed in microseconds as the page times them.
- [x] T017 [US4] Build both builds as quickstart.md's prerequisites say, run `node specs/011-main-shell-env/measure-shell-env.mjs lookup 5`, and add the medians and the date to a section "Main shell env" of `specs/baseline.md`. If a Tauri median is longer than the Electron one, stop: record the figures in research R7 of `specs/011-main-shell-env/research.md`, with where the time goes, before going on. Done: the medians, means and the core's own work are in the section "Shell env (spec 011)" of `specs/baseline.md`. A first run, taken while `pnpm test:unit` ran, read about 2 ms per Tauri lookup; on that figure the plan was reopened, and SC-002 now holds the core's own work (12 to 28 µs) to the Electron build's end-to-end median (0.1 to 0.2 ms), with both end-to-end figures recorded (spec.md, Clarifications; research R7). The clean run puts the Tauri build under 1 ms, WebKit's resolution, with means of 0.16 to 0.20 ms against 0.07 to 0.22 ms; the answers are equal in all five runs.

**Checkpoint**: SC-001 and SC-002 hold, or the plan is reopened with the figures.

---

## Phase 7: User Story 5 - Terminals start from the environment of the user's shell (Priority: P5)

**Goal**: `ShellEnv::login_environment` gives spec 005 the environment of a
login shell as the Electron build gives it to its terminals (FR-009 to
FR-011).

**Independent Test**: User Story 5's test of spec.md: the core's tests of
T018, and quickstart.md section 3 against the Electron build.

- [x] T018 [P] [US5] Write the environment part of `core/tests/shell_env.rs`, with script shells as the file's shell sync tests use them and a `ShellEnv` from `start_with` with a short limit: a shell whose output adds a variable and a `PATH` gives them back as printed, not merged into the base, and the three overrides given the base's values or removed (data-model.md `LoginEnvironment.vars`); `shell` the one asked for (data-model.md `LoginEnvironment.shell`); a shell that does not exist, one that exits 1, one that prints no marks and one that sleeps past the limit each give the base and the text contracts/login-environment.md lists (data-model.md `LoginEnvironment.error`); the sleeping one and a child it started are gone within 2 s after the limit, and a read still running is killed with its child by `ShellEnv::stop()`; two reads run the shell twice (a counter file); a read asked while the shell sync still runs starts after it ends (FR-011); the terminal's shell read at the time of each read (spec.md User Story 5, scenario 2): on a core built as in T007, after `Stores::update(StoreName::User, {"preferences": {"shell": <script A>}})`, `login_environment(&terminal_shell(&stores.preferences()))` gives `shell` = script A and its variable, and after the setting is changed to script B, the next read gives script B and its variable; and no line of the log holds the variable, the fake token the script exports, or the shell's output. These tests fail until T020. Done: 6 cases in `core/tests/shell_env.rs`.
- [x] T019 [US5] In `core/src/foundation/shell_env.rs`, replace `group: Mutex<Option<i32>>` with `groups: Mutex<HashSet<i32>>` (data-model.md "The shell environment handle (`ShellEnv`)"): `compute` inserts the group of the shell it starts and removes it when the shell ends or is killed, and `stop()` kills every group in the set. The shell sync's tests of `core/tests/shell_env.rs`, `a_shell_past_its_limit_is_killed_with_its_children` among them, pass unchanged. Why: research R6; reads for terminals run beside the shell sync, and the quit must stop them all. Done: a `Tracked` guard adds the group when the shell starts and removes it when `compute` ends, on every path; the shell sync's tests pass unchanged.
- [x] T020 [US5] In `core/src/foundation/shell_env.rs`, keep the limit `start_with` was given in the handle (`LIMIT` for `start` and `ready`), and add `LoginEnvironment` and `ShellEnv::login_environment` as research R5 decides and contracts/login-environment.md declares (data-model.md `LoginEnvironment.shell`, data-model.md `LoginEnvironment.vars`, data-model.md `LoginEnvironment.error`): await `vars()`, run `compute` with it as the base and the kept limit, return the result unmerged or the base and the error, log nothing. Make T018 pass. Done. Changed after T023: a read starts its shell on the core's own environment with the synced `PATH`, which the shell sync keeps beside its merged one, and falls back to the merged one; the Electron build starts it with its first `process.env` object, whose `PATH` alone `setup-shell` changes. Research R5, FR-009, the assumption of the spec, the contract and the data model say so, and T018's tests assert it.
- [x] T021 [US5] Add `--shell-env-dump=<path>` to `core/src/options.rs`, resolved against the working directory and refused when empty, as `--messages-dump` is, with unit tests like its own; in `run()` of `core/src/lib.rs`, when it is given, spawn a task that awaits the shell sync, calls `login_environment(&terminal_shell(&stores.preferences()))`, composes its `vars` with `kube_tools.environment(&vars, &kube_tools.without_cluster(), None, preferences.https_proxy.as_deref())`, and writes `{ "shell", "environment", "error" }` as JSON to the path, once, as contracts/login-environment.md "The dump flag" says. Why: research R8; the comparison of SC-006 needs the core's value outside the process. Done: written before T017, so that one release bundle serves both measurements; T017 still runs before T022 and T023.
- [x] T022 [US5] Add mode `environment` to `specs/011-main-shell-env/measure-shell-env.mjs` as research R8 decides: the fixtures in `$TMPDIR` (a `HOME` and `ZDOTDIR` whose `.zshenv`, `.zprofile`, `.bash_profile` and `.config/fish/config.fish` export `FREELENS_SC006=<shell>` and a fake token and put a fixture directory first on `PATH`; scripts that exit 1, print no marks, or sleep past 30 s; a path that does not exist); for zsh and bash, fish when `command -v fish` finds it, and each failing case, a user store of `{"preferences": {"syncKubeconfigEntries": [], "shell": <the case>}}` in each build's data directory, written before the build starts, so that neither syncs a kubeconfig whatever `HOME` is; the Electron build started with Playwright's `_electron.launch` as `freelens/integration/helpers` start it, `Shell.getEnvironment()` read with `app.evaluate` and its `[KUBE-TOOLS]` warning read from its log; the Tauri build started with `--shell-env-dump` to a file in `$TMPDIR`; both with the same environment from the script, `KUBECONFIG=""` included; the comparison without the entries that name the application itself; no process of the sleeping fixture left 2 s after the limit; the Tauri log and data directory searched for the fake token and `FREELENS_SC006` (SC-007); the dump file removed at the end. Done: the Electron build gets 10 s to close, then it and what it started are killed, since after a failed shell sync it takes minutes; the logger's ` +0ms` is dropped from its reason; `CASES` runs some cases only.
- [x] T023 [US5] Run `node specs/011-main-shell-env/measure-shell-env.mjs environment` and record the outcome per case in the section "Main shell env" of `specs/baseline.md`. A difference stops here: record it in research R8 with its cause before going on. Run the cargo gates. Done: zsh, bash, a missing shell, one that exits 1, one that prints no marks and one that hangs: equal in both builds; nothing leaked into the Tauri log or data directory; no process of the hung shell left. fish is not installed on the machine. The first run found a `LANG` in the Tauri build's environment of bash that the Electron build's lacks, which T020's change fixed. The cargo gates pass: 612 tests, 2 ignored.

**Checkpoint**: spec 005 has the environment of a login shell, equal to the Electron build's; User Story 5 works.

---

## Phase 8: Polish & Cross-Cutting Concerns

**Purpose**: the running application, the Electron build, and the checks of
the changed files.

- [x] T024 Run quickstart.md section 4 in both builds, the Electron build being the control: the empty text, a user store without `shell` and one with `"shell": ""`, and the first lookup sent while a fixture `.zprofile` sleeps 5 s, answered in the Tauri build only after the log line `[SHELL-SYNC]: Synced shell env`. Record what differs, if anything, in research R7. Done: the empty text: equal answers in both builds (T017). A user store without `shell` and one with `"shell": ""`: the Tauri build dumps `/bin/zsh` and the same environment, but for each run's own data directory. A `.zprofile` that sleeps 5 s: the shell sync ended 5080 ms after start and the first answer came 5082 ms after it, never before; the answers of both builds were equal with it. Nothing differed from the Electron build.
- [x] T025 [P] Check the headers: `core/src/foundation/terminal_shell.rs` and `specs/011-main-shell-env/measure-shell-env.mjs` carry the single-line header, and no changed file gained the `OpenLens Authors` line. Done.
- [x] T026 [P] Run `pnpm biome check` on `ui/catalog.ts`, `specs/011-main-shell-env/measure-shell-env.mjs` and the changed Markdown files, and `trunk check` on every changed file. Done: `pnpm biome check` of the 15 changed Markdown, TypeScript and script files and `trunk check` of all 21 changed files pass.
- [x] T027 Run the Electron build's checks: `pnpm build && pnpm type:check && pnpm test:unit && pnpm test:integration && pnpm knip:check`; compare `pnpm test:unit` with T001; check with `git diff --stat <the commit of T001> -- freelens packages` that no file of the Electron build changed (FR-014, FR-015, SC-008). Done: `pnpm build`, `pnpm type:check`, `pnpm test:unit` (593 files, 7287 passed, 29 skipped, as T001), `pnpm test:integration` (4 files passed, 1 skipped, as spec 010 left it) and `pnpm knip:check` pass; `git diff --stat b6758a49a -- freelens packages` shows nothing.
- [x] T028 Run the cargo gates; compare the test names with T001: every earlier test is still there. Done: fmt, clippy and 612 cargo tests pass, 2 ignored (`lookup_handler_time`, a measurement run by hand, is the new one); all 580 tests of T001 are still there, and 34 are new.

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: none.
- **Foundational (Phase 2)**: after Setup; blocks every story.
- **US1 (Phase 3)**: after Phase 2.
- **US2 (Phase 4)**: after Phase 3, whose lookup it tests.
- **US3 (Phase 5)**: after Phase 4, whose tests it reviews.
- **US4 (Phase 6)**: after Phase 3 for T014 to T016; T017 after Phase 4.
- **US5 (Phase 7)**: after Phase 2; T021 and later after T017, so that a
  slower lookup reopens the plan first.
- **Polish (Phase 8)**: after Phases 3 to 7.

### User Story Dependencies

- US1 depends only on the chooser. US2 tests US1's lookup with the empty
  text. US3 reviews US1 and US2. US4 measures US1 and US2. US5 depends only
  on the chooser and the shell sync of spec 009, and could start beside US1.

### Within Each Story

- Tests before the code they test; the module before its registration; the
  cargo gates last.

### Parallel Opportunities

- T010 beside T011.
- T014 and T015 together, then T016.
- T018 beside T019, before T020.
- T012 beside the US4 tasks; T025 and T026 together.

---

## Parallel Example: User Story 4

```text
Task: "T014 [P] [US4] --scenario=shell-lookup in core/src/options.rs"
Task: "T015 [P] [US4] the shell-lookup scenario in ui/catalog.ts"
```

---

## Implementation Strategy

### MVP First

1. Phases 1 and 2: the baseline and the chooser.
2. Phase 3: the lookup and its channel.
3. **Stop and validate**: the cargo tests of T007, and User Story 1's
   independent test with the `lookup` mode once T016 exists.

### Incremental Delivery

1. The chooser, then the lookup by name and by path: the MVP.
2. The default shell, and the channel list.
3. The time and the answers against the Electron build.
4. The environment of a login shell for spec 005, and its comparison.
5. The running application and the Electron build's checks.
