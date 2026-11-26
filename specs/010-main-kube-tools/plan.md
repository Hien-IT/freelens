# Implementation Plan: Main Kube Tools

**Branch**: `spec/tauri-port` | **Date**: 2026-11-27 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `specs/010-main-kube-tools/spec.md`

## Summary

The core of the Tauri build runs kubectl for a cluster as the Electron build's
main side does, and gives the tools it starts a way to the cluster through the
application, without freelens-k8s-proxy:

- a listener on `127.0.0.1`, opened when a tool first needs it, serving
  HTTP/1.1 over TLS with a certificate made at each start, refusing any
  request without the secret of the run, and forwarding the rest to the
  cluster through the client of spec 009, watches streamed (research R2);
  kubectl sends no credential over plain HTTP, which a spike showed;
- the secret handed to kubectl by an `exec` plugin that is a `/bin/sh`
  `printf` of `$FREELENS_PROXY_TOKEN`, so no file holds it (R3);
- the proxy kubeconfig of each cluster in the Electron build's place and
  format, written on first use, rewritten when the default namespace changes,
  removed when the cluster is deleted or leaves the catalog (R4);
- the version-matched kubectl: the version chosen from the same
  `versions.json`, prepared once per version under the Electron build's lock,
  downloaded through the application's proxy setting with a 30 s stall
  limit, and put in place only when its SHA-256 equals the pin of
  `checksums.json` (R5 to R7);
- `POST` and `PATCH /api/stack`, `kubectl-apply-all` and `kubectl-delete-all`
  with the Electron build's arguments, files and answers (R8, R10), and the
  kube tools of C15 for spec 005 (R9);
- a Create panel in the Tauri build's own frame page, and `--scenario=apply`
  for the measurement (R11, R13).

The Electron build changes in no file. A script measures both builds with the
same steps (R13).

## Technical Context

**Language/Version**: Rust 1.98.1 for the core
(`freelens-tauri/src-tauri/rust-toolchain.toml`); TypeScript for the Tauri
build's frame page and the measurement script

**Primary Dependencies**: hyper 1.12 gains its `server` feature, which adds
`httpdate` to `Cargo.lock`; `rcgen` (ring backend, no `pem`) is added for the
certificate, with `yasna`, and with any other crate `cargo tree` shows when it
is added, recorded in the pull request (R2); `getrandom` 0.3.4, already
locked, becomes direct (R3). tokio-rustls, rustls, sha2, serde-saphyr,
serde_json and the client of spec 009 are in the crate already. The Electron
build adds no package; the measurement script uses Playwright as spec 009's
does.

**Storage**: `<data>/proxy-kubeconfigs/` (the Electron build's place and
modes); `<data>/binaries/kubectl/<version>/` or the `downloadBinariesPath`
setting, shared with the Electron build under its lock; temporary manifests
under the system temporary directory, removed after each run. The stores are
only read.

**Testing**: cargo unit tests per module of `src/kube_tools/`,
`src/foundation/download.rs` and `src/foundation/lockfile.rs`;
`tests/kube_tools.rs` against spec 009's fake API server, a fake mirror over
HTTP and TLS, and a fake kubectl script, plus the bundled kubectl where the
payload is present; `measure-kube-tools.mjs` for SC-001, SC-002, SC-004,
SC-007 and SC-009; the comparison of [quickstart.md](./quickstart.md).

**Target Platform**: the Tauri build on macOS arm64; the Electron build
unchanged.

**Project Type**: desktop application; a new module directory of the
existing Rust crate, and the Tauri build's frame page.

**Performance Goals**: on the kind cluster, the median time from the frame
sending a ConfigMap to its `ADDED` event, for the first apply after the
connection and for a second one, no longer than the Electron build's
(SC-002).

**Constraints**: kubectl reaches a cluster only through the core; the
listener accepts loopback connections only, after the first tool needs it;
no file and no log line holds the secret or a credential of the user's
kubeconfig; a downloaded kubectl is used only when its digest matches its
pin; no test or measurement reads the user's own `~/.kube` or data
directory; the Electron build changes in no file; no existing test is
removed or weakened.

**Scale/Scope**: two routes, two channels, the kube tools of C15; every
existing test of the area mapped to a core test (R15).

## Constitution Check

_GATE: Must pass before Phase 0 research. Re-check after Phase 1 design._

| Principle                    | Answer for this plan                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Status |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------ |
| VII. Tauri build             | Targets the Tauri build. The Electron build changes in no file, and its build, type check, unit, integration and knip checks run after the change (FR-026). The Tauri build stays macOS arm64 only and gains no extension surface; `PATCH /api/stack` and the two channels, whose senders are the dock's unused patch and the extension API, are answered for completeness of the channel list.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Pass   |
| VIII. Rust core              | A new module directory `src/kube_tools/`, and `foundation/download.rs` and `foundation/lockfile.rs`. kube-rs and tokio carry the requests; hyper's server and tokio-rustls serve the listener. `Cargo.lock` is committed with `httpdate`, `rcgen` and `yasna` added (R2). `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` gate it. No Node ships: kubectl runs as the bundled or downloaded binary, the credential command is `/bin/sh`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Pass   |
| II. Environments             | Rust core: every new module. The frame page and the measurement script are in `freelens-tauri/ui` and `specs/`, outside `freelens/src` and `packages/core/src`, and use no Node in the page. What the page shows comes from the core's answers.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Pass   |
| I. Dependency injection      | No injectable added, moved or renamed; `pnpm build:di` has nothing to regenerate.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | Pass   |
| III. Extension API           | No file of the Electron build changes, so nothing `Common`, `Main` or `Renderer` reaches changes; C15 is the reference the kube tools follow, not a surface of the Tauri build.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Pass   |
| IV. Styling                  | The Create panel adds markup only, with no stylesheet or class system, as specs 004 and 009 left the pages.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | Pass   |
| V. Verified changes          | Cargo tests for each FR, each route and channel, and each existing test (R15). Surroundings: the empty value (an empty manifest, no extra arguments, an empty `PATH`, an empty custom mirror, an empty body), the missing field (no pin, no `metadata`, no `defaultNamespace`, no cluster version), and a change while running (the default namespace changed with a file written, the file removed under a running tool, the cluster disconnected or deleted while kubectl runs, another process holding the lock) are test cases; quickstart repeats each comparison on the Electron build of `main` as the control. Unsaved edits: the Create panel lives outside the parts of the frame page that `cluster-state-sync` re-renders, so its text survives a state change, a disconnect and a reconnect (T016). The running-application check of quickstart section 2 tries an empty text, a manifest without a namespace, and a cluster that goes away while text is typed. Comparators: none added. | Pass   |
| VI. Secrets and supply chain | The downloaded kubectl is verified against `packages/kubectl-versions/build/checksums.json`, embedded at build time, and never run or put in place before; no pin, no download; the bundled kubectl stays verified against `freelens/binaries.lock.json` by `stage-payload.sh`. The secret lives in memory and the tools' environment only; the proxy kubeconfig, the log and the answers carry no credential (FR-016, FR-018). Test certificates are made at test time, as spec 009's.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Pass   |
| Conventions                  | New files get the single-line header; `foundation/lockfile.rs` is code of this port moved, and keeps its header. Scratch output goes to `$TMPDIR`. Nothing is added to `docs/`. The channel list's main-kube-tools rows and routes.md of spec 004 are updated (FR-021).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Pass   |

Re-check after Phase 1 design: unchanged. The contracts add no Tauri command
and no capability; what reaches outside the core is the loopback listener of
[contracts/access.md](./contracts/access.md), the answers of
[contracts/stack.md](./contracts/stack.md), files in the data directory, and
log lines.

## Project Structure

### Documentation (this feature)

```text
specs/010-main-kube-tools/
├── spec.md
├── plan.md                       # this file
├── research.md                   # Phase 0
├── data-model.md                 # Phase 1
├── quickstart.md                 # Phase 1
├── contracts/                    # Phase 1
│   ├── access.md                 # the listener, the secret, the proxy kubeconfig
│   ├── kubectl.md                # the version, the preparation, the download, the reports
│   ├── stack.md                  # the /api/stack routes and the two channels
│   └── kube-tools-api.md         # KubeTools, as the other core areas use it
├── measure-kube-tools.mjs        # written in implementation (R13)
├── checklists/
│   └── requirements.md
└── tasks.md                      # /speckit-tasks
```

### Source Code (repository root)

```text
freelens-tauri/src-tauri/
├── Cargo.toml                    # hyper: + server; + rcgen; + getrandom
├── src/
│   ├── lib.rs                    # KubeTools after Clusters; its routes and channels
│   ├── options.rs                # --scenario=apply
│   ├── kube_tools/               # new
│   │   ├── mod.rs                # KubeTools, register()
│   │   ├── kubectl.rs            # version, path, preparation, download (R5, R6)
│   │   ├── access.rs             # listener, certificate, secret, forwarding (R2, R3)
│   │   ├── proxy_kubeconfig.rs   # the proxy kubeconfig and its life (R4)
│   │   ├── applier.rs            # apply, patch, apply-all, delete-all, routes, channels (R8, R10)
│   │   └── env.rs                # the kube tools of C15 (R9)
│   ├── foundation/
│   │   ├── download.rs           # + download_binary (R7)
│   │   ├── lockfile.rs           # new: the lock of cluster/kubeconfig_edit.rs, + waiting (R6)
│   │   └── paths.rs              # + the bundled kubectl's path
│   └── cluster/
│       └── kubeconfig_edit.rs    # uses foundation/lockfile.rs
└── tests/
    └── kube_tools.rs             # new; uses tests/fake_api

freelens-tauri/ui/src/renderer/cluster.ts       # the Create panel, --scenario=apply (R11)

specs/002-messaging-for-tauri/contracts/channel-list.md # main-kube-tools rows (FR-021)
specs/004-cluster-frames/contracts/routes.md            # the /api/stack rows (R10)
specs/baseline.md                                       # the figures of R13
```

**Structure Decision**: one module directory, `src/kube_tools/`, because every
part serves one shared handle, `KubeTools`, which spec 005, main-helm and
main-port-forward will take its kubectl, proxy kubeconfig and environment
from, as they take the client from `Clusters`. The listener and the proxy
kubeconfig are modules of their own because helm and the terminals use them
without the applier. The download and the lock go into `foundation/`
because they are not about kubectl: the download serves any binary, and the
lock already serves the kubeconfig edits.

### Implementation order

Risk first:

1. **The access** (Tauri): `access.rs` with the certificate, the secret,
   the checks and the streamed forwarding, and `proxy_kubeconfig.rs`; the
   bundled kubectl run against spec 009's fake API server over TLS through
   it, a watch included. A failure here (rcgen, hyper's server, kubectl's
   acceptance of the certificate) reopens R2 before anything else is built.
2. **Applying** (Tauri): `applier.rs` with a fake kubectl, then the bundled
   one, the routes and the channels; a first `apply` run of the measurement
   against the Electron build.
3. **The version-matched kubectl** (Tauri): `lockfile.rs`, `download_binary`,
   `kubectl.rs`, against the fake mirror and a second process holding the
   lock.
4. **The kube tools** (Tauri): `env.rs`.
5. **The page** (Tauri): the Create panel and `--scenario=apply`.
6. **Measurements and the lists** (both): `measure-kube-tools.mjs` in full,
   the figures in `specs/baseline.md`, the channel list and routes.md.

## Complexity Tracking

No violation to justify.
