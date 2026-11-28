# Implementation Plan: Main Shell Env

**Branch**: `spec/tauri-port` | **Date**: 2026-11-28 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `specs/011-main-shell-env/spec.md`

## Summary

The core of the Tauri build answers `look-up-terminal-shell` as the Electron
build's main side does, and gives the terminals of spec 005 the environment
of a login shell:

- the shell chosen by one rule for the lookup, the terminal and the shell
  sync: the text or saved setting, else the login shell, `SHELL`,
  `PTYSHELL`, `zsh`; the core's chooser gains `PTYSHELL`, which the Electron
  build's shell sync already reads (research R2);
- the file found as `findUnixShellFile` finds it, on the `PATH` the shell sync
  leaves, waited for while it runs, with Node's `path.posix.join` ported so
  that the answer is the same text, in one blocking task (R1, R3, R4);
- `ShellEnv::login_environment`, which reruns the shell sync's own reading
  for any shell on the shell sync's environment, unmerged, with the
  environment and the reason on failure, and tracks every shell's process
  group so the limit and the quit kill them with their children (R5, R6);
- `--scenario=shell-lookup` and `--shell-env-dump` for a script that compares
  both builds' answers, times and environments (R7, R8).

The Electron build changes in no file.

## Technical Context

**Language/Version**: Rust 1.98.1 for the core
(`freelens-tauri/src-tauri/rust-toolchain.toml`); TypeScript for the Tauri
build's main window page and the measurement script

**Primary Dependencies**: none added. `libc` (`getpwuid_r`, `access`),
`tokio` (`spawn_blocking`, `process`), `serde` and `uuid` are in the crate
already (R10). The measurement script uses Playwright as spec 010's does.

**Storage**: none. The lookup and the environment are computed per request;
the dump file is written only when the flag names one.

**Testing**: cargo unit tests in `src/foundation/terminal_shell.rs` and
`src/foundation/shell_env.rs` with real files in a temporary directory;
`tests/shell_env.rs` for the channel through the messaging routes of a core
built with `register_core`, and for the environment of a login shell with
script shells; `measure-shell-env.mjs` for SC-001, SC-002, SC-006 and SC-007
(R7 to R9).

**Target Platform**: the Tauri build on macOS arm64; the Electron build
unchanged.

**Project Type**: desktop application; one new file and changes in the
existing Rust crate, and a scenario in the Tauri build's main window page.

**Performance Goals**: the core's own work for a lookup of the default
shell, a shell by name and one by path no longer than the Electron build's
median from a view's request to its answer; both builds' end-to-end medians
recorded beside spec 002's round trip (SC-002, research R7).

**Constraints**: the lookup starts no process and writes no file; the answer
is the same text as the Electron build's; the environment of a login shell
and the shell's output are never logged; no shell outlives its limit or the
quit; no test or measurement reads the user's own startup files, shell
setting or `~/.kube`; the Electron build changes in no file; no existing test
is removed or weakened.

**Scale/Scope**: one channel, one core API for spec 005, two flags; seven
existing test cases mapped to core tests (R9).

## Constitution Check

_GATE: Must pass before Phase 0 research. Re-check after Phase 1 design._

| Principle                    | Answer for this plan                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Status |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------ |
| VII. Tauri build             | Targets the Tauri build. The Electron build changes in no file; its build, type check, unit, integration and knip checks run after the change (FR-015). The Tauri build stays macOS arm64 only and gains no extension surface: the Electron build's extension API is only the yardstick of SC-006.                                                                                                                                                                                                                                                                                                                                   | Pass   |
| VIII. Rust core              | One new file, `src/foundation/terminal_shell.rs`, and changes in `foundation/shell_env.rs`, `foundation/mod.rs`, `lib.rs` and `options.rs`. tokio runs the shells and the blocking file checks. No dependency added, so `Cargo.lock` does not change. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` gate it. No Node ships.                                                                                                                                                                                                                                                                      | Pass   |
| II. Environments             | Rust core: every changed or new file of `src-tauri`. The scenario lives in `freelens-tauri/ui`, the script in `specs/`, both outside `freelens/src` and `packages/core/src`; the page uses no Node. The default shell the renderer will show comes from the core over the request channel, as the principle requires.                                                                                                                                                                                                                                                                                                                | Pass   |
| I. Dependency injection      | No injectable added, moved or renamed; `pnpm build:di` has nothing to regenerate.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Pass   |
| III. Extension API           | No file of the Electron build changes, so nothing `Common`, `Main` or `Renderer` reaches changes. `Shell.getEnvironment()` is read by the measurement only.                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Pass   |
| IV. Styling                  | No markup or stylesheet: the scenario sends requests and posts marks only.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | Pass   |
| V. Verified changes          | Cargo tests for each FR and each existing test case (R9). Surroundings: the empty value (the empty text, an empty search path entry, an empty `SHELL`, a shell that prints no marks), the missing field (no login shell, no `PATH`, no `shell` in the user store), and a change while running (a lookup and a read sent while the shell sync runs, a file that gains or loses its execute bit between two lookups, the setting changed between two reads) are test cases; quickstart section 4 repeats them in the running application with the Electron build as the control. Comparators and views with unsaved edits: none added. | Pass   |
| VI. Secrets and supply chain | The environment of a login shell may hold the user's tokens: it is never logged or sent to a view (FR-011, SC-007); the dump flag writes it only to the path the person starting the build names, as the other dump flags do, and the measurement removes it. No binary is added or downloaded.                                                                                                                                                                                                                                                                                                                                      | Pass   |
| Conventions                  | The new files get the single-line header. Scratch output and fixtures go to `$TMPDIR`. Nothing is added to `docs/`. The main-shell-env row of the channel list (FR-012) and the line "The shell" of `contracts/shell-sync.md` of spec 009 (R2) are updated.                                                                                                                                                                                                                                                                                                                                                                          | Pass   |

Re-check after Phase 1 design: unchanged. The contracts add no Tauri command
and no capability; what reaches outside the core is the answer of
[contracts/terminal-shell-lookup.md](./contracts/terminal-shell-lookup.md),
the shells started by
[contracts/login-environment.md](./contracts/login-environment.md), and the
dump file when asked for.

## Project Structure

### Documentation (this feature)

```text
specs/011-main-shell-env/
├── spec.md
├── plan.md                          # this file
├── research.md                      # Phase 0
├── data-model.md                    # Phase 1
├── quickstart.md                    # Phase 1
├── contracts/                       # Phase 1
│   ├── terminal-shell-lookup.md     # the channel, the shell, the file
│   └── login-environment.md         # the API for spec 005, the dump flag
├── measure-shell-env.mjs            # written in implementation (R7, R8)
├── checklists/
│   └── requirements.md
└── tasks.md                         # /speckit-tasks
```

### Source Code (repository root)

```text
freelens-tauri/src-tauri/
├── src/
│   ├── lib.rs                       # registers the lookup after Clusters; --shell-env-dump
│   ├── options.rs                   # --scenario=shell-lookup, --shell-env-dump
│   └── foundation/
│       ├── mod.rs                   # + pub mod terminal_shell
│       ├── terminal_shell.rs        # new: lookup, posix_join, the channel (R1, R3, R4)
│       └── shell_env.rs             # shell_of + PTYSHELL, terminal_shell,
│                                    # login_environment, groups (R2, R5, R6)
└── tests/
    └── shell_env.rs                 # the channel from each kind of view,
                                     # the environment of a login shell

freelens-tauri/ui/src/renderer/catalog.ts        # --scenario=shell-lookup (R7)

specs/002-messaging-for-tauri/contracts/channel-list.md     # main-shell-env row (FR-012)
specs/009-main-cluster-connection/contracts/shell-sync.md   # PTYSHELL in "The shell" (R2)
specs/baseline.md                                           # the figures of R7
```

**Structure Decision**: The lookup is one file under `foundation/`, beside
the shell sync it reads, because it needs nothing else; it reaches the shell
sync through a closure over `Clusters::shell()`, so `foundation` does not
depend on `cluster`. The environment of a login shell is a method of
`ShellEnv`, because it is the shell sync's own reading run again, on the
shell sync's environment, and the process groups it must kill at quit are
the ones `ShellEnv::stop()` already kills.

### Implementation order

Risk first:

1. **The lookup** (Tauri): the chooser with `PTYSHELL`, `posix_join`, the
   file search, the channel and its tests. The join's outputs are checked
   against Node before anything else uses them.
2. **The time** (both): the `lookup` mode of `measure-shell-env.mjs` and
   `--scenario=shell-lookup`. A Tauri median above the Electron one reopens
   R3 and R7 (the messaging path is the larger share of the time) before the
   rest is built.
3. **The environment of a login shell** (Tauri): the process group set,
   `login_environment`, `terminal_shell`, and `tests/shell_env.rs`.
4. **The comparison** (both): `--shell-env-dump` and the `environment` mode.
5. **The lists** (docs): the channel list row, spec 009's contract line, and
   the figures in `specs/baseline.md`.

## Complexity Tracking

No violation to justify.
