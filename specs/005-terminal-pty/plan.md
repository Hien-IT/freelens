# Implementation Plan: Terminal

**Branch**: `spec/tauri-port` | **Date**: 2026-11-29 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `specs/005-terminal-pty/spec.md`, and the
plan input: portable-pty in the Rust core; xterm.js stays in the renderer;
the data path uses the channels from specs/002-messaging-for-tauri; the
login-shell environment is computed in the core, as the Electron main does
today.

## Summary

The core of the Tauri build runs the terminals that the Electron build's main
side runs, and the Tauri build's own pages show them:

- each terminal's shell in a pty of `portable-pty` 0.9.0, proven on this
  machine for size, resize, echo, exit code and kill (research R1);
- the terminal's data on four channels of spec 002 whose payloads are the
  Electron build's own terminal messages: output coalesced per terminal with
  `send_appending_to`, kept in order with a new `send_after`, and bounded to
  1 MiB per terminal by pausing the pty while a view does not read
  (R2 to R4);
- single-use tokens tied to the view, on the two channels of terminal-pty,
  whose type becomes a base64 string in both builds without changing the
  extension API (R5, R6);
- the shell, its arguments, its directory and its environment as the
  Electron build composes them, from the login-shell environment of spec 011
  and the kube tools of spec 010, with the init scripts of a cluster terminal
  and the same status lines (R7 to R10);
- the node terminal's pod, watch, attach through kubectl and removal (R11);
- the end of a shell on a close, an exit, a cluster's disconnect and the
  quit, and its resume after a reload (R12);
- a dock of xterm.js 6 in the catalog page and in the frame page, with the
  user's font settings, the macOS keys, copy and paste through
  `navigator.clipboard`, and the styles xterm needs under the pages' policy
  (R13 to R15);
- `measure-terminal.mjs` for the comparison with the Electron build (R16).

The Electron build changes only the type of the token channels (R6).

## Technical Context

**Language/Version**: Rust 1.98.1 for the core
(`freelens-tauri/src-tauri/rust-toolchain.toml`); TypeScript for the Tauri
build's pages, the Electron build's token channels and the measurement script

**Primary Dependencies**: `portable-pty` 0.9.0 is added to the core, with
`nix` 0.28, `filedescriptor`, `serial2`, `shell-words`, `downcast-rs`,
`shared_library`, and the Windows-only `winapi` and `winreg` in `Cargo.lock`
(R1). The pages add `@xterm/xterm` 6.0.0 (patched), `@xterm/addon-fit`
0.11.0 and `@xterm/addon-web-links` 0.12.0 from the pnpm catalog. kube-rs,
tokio, serde and the client, the kube tools and the shell environment of
specs 009 to 011 are in the core already. The measurement script uses
Playwright as the earlier ones do.

**Storage**: the init scripts in the directory of a cluster's kubectl
version, shared with the Electron build (R9). Tokens, terminals, the
environment cache and the output in flight live in memory.

**Testing**: cargo unit tests per module of `core/src/terminal/` and of the
messaging additions; `core/tests/terminal.rs` with real shells in ptys, real
bash and zsh for the init scripts, spec 009's fake API server for the node
terminal and a fake kubectl script for its attach; the Electron build's
existing tests for its token change; `measure-terminal.mjs` for SC-001,
SC-003, SC-004 and SC-006 to SC-008; quickstart section 4 for SC-005 and the
docks.

**Target Platform**: the Tauri build on macOS arm64; the Electron build
unchanged but for the token's type.

**Project Type**: desktop application; a new module directory of the
existing Rust crate, a terminal dock in the Tauri build's pages, and a typed
change of two channels in the Electron build.

**Performance Goals**: 95 % of typed characters echoed within 50 ms; 10 MB
of output whole and in order in at most twice the Electron build's time
(SC-006).

**Constraints**: a token opens one terminal, of its scope and tab, from its
view, once; output reaches only the owner view; at most 1 MiB of output
waits per terminal; no shell outlives its tab, its cluster's connection or
the application; no node terminal's pod outlives its terminal; tokens,
input, output and the environment are never logged; no test or measurement
reads the user's own `~/.kube` or startup files; the extension API does not
change; no existing test is removed or weakened.

**Scale/Scope**: four new channels, two retyped; three kinds of terminal;
five terminals at once in the checks; every applicable case of seven test
files of the Electron build mapped to core tests (R17).

## Constitution Check

_GATE: Must pass before Phase 0 research. Re-check after Phase 1 design._

| Principle                    | Answer for this plan                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | Status |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------ |
| VII. Tauri build             | Targets the Tauri build, macOS arm64 only, with no extension surface. The Electron build changes the type of `cluster:shell-api` and `app:standalone-shell-api` (FR-017) and keeps its behaviour; its build, type check, unit, integration and knip checks run after the change, and the manual steps of quickstart section 4 repeat on `main` as the control (FR-020, FR-021).                                                                                                                                                                                                                                                                                                                                                                       | Pass   |
| VIII. Rust core              | A new module directory `core/src/terminal/`, two functions added to `core/src/messaging`, a disconnect listener in `core/src/cluster`, a policy line in `core/src/scheme.rs`. `portable-pty` and its dependencies enter `Cargo.lock`, which is committed. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` gate it. No Node ships: the shells are the user's, kubectl and helm the pinned ones.                                                                                                                                                                                                                                                                                                                      | Pass   |
| II. Environments             | Rust core: every new or changed file of `src-tauri`. In the Electron build: `common/ipc/shell-token-channels.ts` (common: a type only), the two listeners under `main/freelens-proxy` (main: `Buffer` to base64), the two requesters under `renderer/api` (renderer: base64 decoded with `atob`, no Node). The Tauri pages and the script are outside `freelens/src` and `packages/core/src`; the pages use no Node. The environment a terminal shows comes from the core (Principle II, last rule).                                                                                                                                                                                                                                                  | Pass   |
| I. Dependency injection      | Existing injectables change their bodies only; none is added, moved or renamed, so `pnpm build:di` has nothing to regenerate.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Pass   |
| III. Extension API           | `TerminalApi` and `RequestShellToken` are published and keep their types: the requesters decode the new string back into a `Uint8Array` (R6). The token channels are not reached by the API. Nothing else of `Common`, `Main` or `Renderer` changes.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | Pass   |
| IV. Styling                  | The Tauri pages are outside `packages/core` and `packages/ui-components`, which the four systems govern; they keep using markup, with xterm's own stylesheet and one small stylesheet of the dock imported by the page, as spec 010's panel stayed markup. The Electron build's styles do not change.                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Pass   |
| V. Verified changes          | Cargo tests for each FR and each mapped Electron test case (R17); the Electron build's token tests keep every assertion with the new type. Surroundings: the empty value (an empty shell setting, an empty `terminalCWD`, an empty paste, a resize to the same size), the missing field (no `terminalConfig`, no `nodeShellImage`, no `imagePullSecret`, no init scripts written), a change in the cluster while the view is open (a disconnect with terminals open, a node pod that fails, the shell setting or the font changed with terminals open, a reload). Quickstart section 4 repeats them in the running application with `main` as the control. Comparators: none added. Unsaved edits: the docks hold no edited data of a watched object. | Pass   |
| VI. Secrets and supply chain | Tokens are 128 random bytes, compared in constant time, spent on use, bounded, never logged; the secret of spec 010 reaches a shell only through the environment `KubeTools::environment` composes. No binary is added: kubectl and helm stay the pinned ones of spec 010. `portable-pty` is a crates.io dependency locked in `Cargo.lock`.                                                                                                                                                                                                                                                                                                                                                                                                           | Pass   |
| Conventions                  | New files get the single-line header; the files of the Electron build that change keep theirs. Scratch output goes to `$TMPDIR`. Nothing is added to `docs/`. The channel list's section "terminal-pty (005)" and the policy rows of `specs/004-cluster-frames` are updated (FR-019).                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Pass   |

Re-check after Phase 1 design: unchanged. The contracts add no Tauri command
and no capability; what reaches outside the core is the shells it starts, the
node terminals' pods, the init scripts, the answers and messages of
[contracts/channels.md](./contracts/channels.md), and log lines without user
data. The policy line `style-src 'self' 'unsafe-inline'` (R15) lets styles in,
not scripts.

## Project Structure

### Documentation (this feature)

```text
specs/005-terminal-pty/
├── spec.md
├── plan.md                       # this file
├── research.md                   # Phase 0
├── data-model.md                 # Phase 1
├── quickstart.md                 # Phase 1
├── contracts/                    # Phase 1
│   ├── channels.md               # tokens, open, data, ending, messaging additions
│   ├── environment.md            # shell, arguments, directory, environment, init scripts, status
│   └── node-shell.md             # the pod, the wait, the attach, the removal
├── measure-terminal.mjs          # written in implementation (R16)
├── checklists/
│   └── requirements.md
└── tasks.md                      # /speckit-tasks
```

### Source Code (repository root)

```text
freelens-tauri/src-tauri/
├── Cargo.toml                    # + portable-pty
├── src/
│   ├── lib.rs                    # Terminals after KubeTools; channels; quit; reopened queues
│   ├── options.rs                # --scenario=terminal
│   ├── scheme.rs                 # style-src in both policies (R15)
│   ├── messaging/
│   │   ├── mod.rs                # + send_after, appending_len
│   │   └── queues.rs             # the same, in the queues
│   ├── cluster/
│   │   └── mod.rs                # + on_disconnected
│   └── terminal/                 # new
│       ├── mod.rs                # Terminals, the channels, the life (R2, R12)
│       ├── tokens.rs             # mint, check, bound (R5)
│       ├── session.rs            # pty, reader, writer, UTF-8, flow control (R1, R3, R4)
│       ├── shell.rs              # arguments, directory, environment, cache, init scripts (R7 to R9)
│       ├── status.rs             # status lines, progress throttle (R10)
│       └── node.rs               # the node terminal's pod (R11)
└── tests/
    └── terminal.rs               # new; uses tests/fake_api

freelens-tauri/package.json                       # + @xterm/xterm, addon-fit, addon-web-links
freelens-tauri/ui/src/renderer/
├── terminal/                     # new: dock, terminal, keys, settings, fonts, scenario, styles (R13, R16)
├── catalog.ts                    # the standalone dock; the frame's clipboard `allow` (R14)
└── cluster.ts                    # the cluster's dock and its nodes

packages/core/src/
├── common/ipc/shell-token-channels.ts                                         # string (R6)
├── main/freelens-proxy/proxy-functions/shell-request-authenticator/*-listener.injectable.ts  # base64
└── renderer/api/request-{cluster,standalone}-shell-token.injectable.ts        # decode to Uint8Array

specs/002-messaging-for-tauri/contracts/channel-list.md   # terminal-pty (005) rows (FR-019)
specs/004-cluster-frames/                                  # the policy and the frame's allow attribute
specs/baseline.md                                          # the figures of R16
```

**Structure Decision**: one module directory, `core/src/terminal/`, because
every part serves one handle, `Terminals`, which owns the running shells and
is ended at quit; the shell's composition, the tokens, the pty and the node
pod are modules of their own because each has its own tests and its own
Electron counterpart. The messaging additions belong to `core/src/messaging`,
since any later stream can use them; the disconnect listener belongs to
`Clusters`, which owns the connection. The docks are one module of the pages,
used by both.

### Implementation order

Risk first:

1. **The page's ground** (Tauri): xterm 6 drawn in the catalog page and a
   cluster frame under the new `style-src`, and `navigator.clipboard` read
   and written on a click in both. A failure reopens R14 or R15 before
   anything is built on them.
2. **The data path** (Tauri): the messaging additions, `session.rs`,
   `tokens.rs` and a standalone terminal end to end; the latency and the
   throughput of SC-006 measured against the Electron build at once. A miss
   reopens R3.
3. **The environment** (Tauri): `shell.rs`, `status.rs`, the cache, the init
   scripts with real bash and zsh, the cluster terminal.
4. **The life** (Tauri): close, exit, disconnect, quit, reload, a reopened
   queue, the bound and its pause.
5. **The node terminal** (Tauri): `node.rs` against the fake API server, then
   the kind cluster.
6. **The token's type** (Electron): the channels, listeners, requesters and
   their tests.
7. **The docks** (Tauri): tabs, settings, fonts, keys, copy and paste.
8. **Measurements and the lists** (both): `measure-terminal.mjs` in full, the
   figures in `specs/baseline.md`, the channel list and spec 004's rows.

## Complexity Tracking

No violation to justify.
