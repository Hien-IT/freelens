# Implementation Plan: Main Port Forward

**Branch**: `spec/tauri-port` | **Date**: 2026-11-29 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `specs/012-main-port-forward/spec.md`

## Summary

The core of the Tauri build starts, gets and stops port forwards of pods and
services on the routes of the Electron build, answers
`wait-until-port-free`, and the Tauri build's own cluster frame page gains a
Port Forwards panel that keeps the list as the Electron build's store does:

- a new area `src/port_forward/`, with `PortForwards` keeping one slot per
  key (cluster, kind, namespace, name, port), joining concurrent starts of a
  key into one, and forgetting a forward as soon as its kubectl ends
  (research R1, R5, R6);
- each forward runs the bundled kubectl's `port-forward` with the Electron
  build's arguments, the proxy kubeconfig and the secret of spec 010, and
  counts as started once kubectl reports its port and the port answers,
  within the Electron build's limits (R3, R4);
- the requests read and answered as the Electron router reads and answers
  them, the main window's requests refused as for every cluster route (R2);
- forwards ended by `SIGTERM` on a stop, on their cluster's disconnect and at
  quit (R6); the free-port wait checked as `tcp-port-used` checks it (R7);
- the panel in `freelens-tauri/ui/src/renderer/port-forwards.ts`, with the
  list in the frame's local storage under `port_forwards`, restored when the
  cluster is first ready (R8);
- `--scenario=port-forward` and `measure-port-forward.mjs` to compare both
  builds on the kind cluster (R10).

The Electron build changes in no file.

## Technical Context

**Language/Version**: Rust 1.98.1 for the core
(`freelens-tauri/src-tauri/rust-toolchain.toml`); TypeScript for the Tauri
build's cluster frame page and the measurement script

**Primary Dependencies**: none added. `tokio` (`process`, `net`, `time`,
`io-util`), `futures` (`Shared`), `libc` (`kill`), `http` and `serde_json`
are in the crate already; the page uses `@freelensapp/messaging`, as it does
now (R11). The script uses Playwright for the Electron build, as spec 010's
does.

**Storage**: the core keeps the running forwards in memory only. The panel
keeps its list in the frame's local storage file
(`<data directory>/lens-local-storage/<clusterId>.json`, key
`port_forwards`) through the channels of spec 007.

**Testing**: cargo unit tests in `src/port_forward/*.rs` (query and path
parsing, the report line, the free-port check on real sockets);
`tests/port_forward.rs` for the routes and the channel through a core built
with `register_core`, a fake cluster and a fake kubectl that listens with
`/usr/bin/nc` (R9); `measure-port-forward.mjs` on the kind cluster for
SC-001, SC-002, SC-003, SC-005, SC-008 and SC-011 (R10); quickstart section
5 by hand for SC-010.

**Target Platform**: the Tauri build on macOS arm64; the Electron build
unchanged.

**Project Type**: desktop application; a new area in the existing Rust
crate, a panel in the Tauri build's cluster frame page.

**Performance Goals**: none set by the input. A start answers within the
Electron build's limits (15 s for the report, 15 s for the port to answer);
a stopped forward's port is free within the 1 s the view waits (SC-002);
every kubectl of a forward is gone within 2 s of a disconnect or a quit
(SC-005).

**Constraints**: the answers are the Electron build's bytes but for the
differences the spec names (one kubectl per key, forwards ended on a
disconnect and at quit) and the main window's `404`; kubectl gets every
value as one argument; the secret and kubectl's environment and output are
never logged; standard output is read for the forward's whole life; no test
or measurement touches the user's own clusters or `~/.kube`; the Electron
build changes in no file; no existing test is removed or weakened.

**Scale/Scope**: three routes and one channel; one panel; five existing test
cases mapped to core tests (R9).

## Constitution Check

_GATE: Must pass before Phase 0 research. Re-check after Phase 1 design._

| Principle                    | Answer for this plan                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Status                                           |
| ---------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------ |
| VII. Tauri build             | Targets the Tauri build, and brings port-forward, one of the areas parity needs. The Electron build changes in no file; its build, type check, unit, integration, Biome and knip checks run after the change (FR-019, FR-020). The Tauri build stays macOS arm64 only and gains no extension surface.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Pass                                             |
| VIII. Rust core              | A new area, `src/port_forward/mod.rs` and `src/port_forward/kubectl.rs`, and changes in `lib.rs`, `options.rs` and `kube_tools/mod.rs` (one accessor). tokio runs kubectl and the connection checks. No dependency added, so `Cargo.lock` does not change. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` gate it. No Node ships.                                                                                                                                                                                                                                                                                                                                                                                                                     | Pass                                             |
| II. Environments             | Rust core: every new or changed file of `src-tauri`. The panel lives in `freelens-tauri/ui`, the script in `specs/`, both outside `freelens/src` and `packages/core/src`; the page uses no Node, and reaches the core only over the routes and the request channels. What the panel shows about the forwards (status, local port) comes from the core, over the routes of main-port-forward rather than a request channel: a deviation, recorded in Complexity Tracking.                                                                                                                                                                                                                                                                                                                 | Pass (deviation recorded in Complexity Tracking) |
| I. Dependency injection      | No injectable added, moved or renamed; `pnpm build:di` has nothing to regenerate.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Pass                                             |
| III. Extension API           | No file of the Electron build changes, so nothing `Common`, `Main` or `Renderer` reaches changes.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Pass                                             |
| IV. Styling                  | The panel is plain elements with accessible names and no stylesheet, as the Create panel of spec 010; the four styling systems govern `freelens/` and `packages/`, which do not change.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | Pass                                             |
| V. Verified changes          | Cargo tests for each row of the contracts and each existing test case (R9). Surroundings: the empty value (an empty local port, an empty name, an empty `address`, an empty saved list, a saved entry without `status`), the missing field (a query without `port` or `forwardPort`, a missing local storage file), and a change while running (the pod deleted while forwarded, the cluster disconnected or removed, a concurrent start of the same key, a stop during a start) are test cases or quickstart steps; quickstart section 5 repeats them in the running application with the Electron build of `main` as the control. Comparators: none added. A view's unsaved edits: the panel's inputs live outside the elements each cluster state replaces, as the Create panel's do. | Pass                                             |
| VI. Secrets and supply chain | The secret reaches kubectl only through `env::with_access`; neither it nor kubectl's environment or output is logged (FR-012, SC-008). The bundled kubectl is the one `freelens/binaries.lock.json` pins and the build verifies; nothing is downloaded. The measurement pulls no image.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | Pass                                             |
| Conventions                  | The new files get the single-line header. Scratch output and fixtures go to `$TMPDIR`. Nothing is added to `docs/`. The main-port-forward row of the channel list and three rows of the route table of spec 004 are updated (FR-017).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Pass                                             |

Re-check after Phase 1 design: unchanged. The contracts add no Tauri command
and no capability; what reaches outside the core is the answers of
[contracts/routes.md](./contracts/routes.md) and
[contracts/wait-until-port-free.md](./contracts/wait-until-port-free.md),
and the kubectl processes they start, which reach only the frame's own
cluster through the access of spec 010 and listen only on the address the
request names, `localhost` by default, as in the Electron build.

## Project Structure

### Documentation (this feature)

```text
specs/012-main-port-forward/
├── spec.md
├── plan.md                          # this file
├── research.md                      # Phase 0
├── data-model.md                    # Phase 1
├── quickstart.md                    # Phase 1
├── contracts/                       # Phase 1
│   ├── routes.md                    # the three routes, their answers, the kubectl run
│   ├── wait-until-port-free.md      # the channel
│   ├── core-api.md                  # PortForwards, its wiring in lib.rs
│   └── panel.md                     # the panel and --scenario=port-forward
├── measure-port-forward.mjs         # written in implementation (R10)
├── checklists/
│   └── requirements.md
└── tasks.md                         # /speckit-tasks
```

### Source Code (repository root)

```text
freelens-tauri/src-tauri/
├── src/
│   ├── lib.rs                       # PortForwards after KubeTools; its routes; stop_all at exit
│   ├── options.rs                   # --scenario=port-forward
│   ├── kube_tools/mod.rs            # + bundled_kubectl()
│   └── port_forward/
│       ├── mod.rs                   # new: slots, routes, channel, disconnect, stop_all (R1, R2, R5, R6, R7)
│       └── kubectl.rs               # new: start, report line, port checks, Timing (R3, R4, R7)
└── tests/
    ├── port_forward.rs              # new: routes and channel with a fake kubectl (R9)
    ├── fake_api/mod.rs              # + the port-forward fake kubectl, free_port() (R9)
    └── fixtures/port-forward/
        └── pf-echo.yaml             # new: the kind workload of the core's test and the script (R10)

freelens-tauri/ui/src/renderer/
├── port-forwards.ts                 # new: the panel and its storage (R8)
├── cluster.ts                       # mounts the panel; --scenario=port-forward (R10)
└── catalog.ts                       # opens the kind cluster for --scenario=port-forward (R10)

specs/002-messaging-for-tauri/contracts/channel-list.md   # main-port-forward row (FR-017)
specs/004-cluster-frames/contracts/routes.md              # three route rows (FR-017)
```

**Structure Decision**: Port-forward is an area of its own, as R9 of spec
001 orders it, beside `kube_tools` and `terminal`, which it follows in
shape: a cheap-to-clone handle built in `build()`, a disconnect listener on
`Clusters`, and a synchronous stop in the exit handler. It takes everything
about reaching a cluster from `KubeTools`, so it adds no path to a cluster
of its own. The panel is a file of its own next to `cluster.ts`, which
mounts it as it mounts the dock.

### Implementation order

Risk first:

1. **The real kubectl through the access** (Tauri): an ignored test that
   runs the bundled kubectl's port-forward through the access against the
   kind cluster, run by hand, before the rest (T004; the route follows in
   T012): kubectl's port-forward is the first long-lived upgrade through the
   access besides the terminal's attach, and a refusal there reopens R3.
2. **The forward** (Tauri): `kubectl.rs` (start, report, port checks, free
   check) with its unit tests and the fake kubectl.
3. **The area** (Tauri): slots, joined starts, the three routes, the
   channel, the disconnect, `stop_all`, the wiring in `lib.rs`, and
   `tests/port_forward.rs`.
4. **The answers** (both): `measure-port-forward.mjs answers`, and the core's
   tests aligned with the recorded answers.
5. **The panel** (Tauri): `port-forwards.ts`, its storage and restore,
   `--scenario=port-forward`.
6. **The checks** (both): the `traffic`, `quit` and `secrets` modes, and
   quickstart section 5 by hand with the Electron build of `main` as the
   control.
7. **The lists** (docs): the channel list row and the route table rows.

## Complexity Tracking

| Deviation                                                                                                                                                                                         | Why needed                                                                                                                                                                                                                                       | Simpler alternative rejected because                                                                                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| Principle II: the panel shows the status and the local port of a forward from the answers of the routes of main-port-forward, where the principle asks for a value to come over a request channel | The input asks for port forwards "through the routes of the core", and FR-015 needs the renderer's own view, which replaces the panel, to reach the same routes unchanged; the Electron build's store reads the same values over the same routes | A request channel for the status would add a second path that the renderer never uses, and the panel would then differ from the view that replaces it |
