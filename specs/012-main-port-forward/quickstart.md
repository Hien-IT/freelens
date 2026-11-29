# Quickstart: Main Port Forward

How to check that the feature works. Every run uses a temporary data directory
that syncs only the kubeconfig of the kind cluster; nothing here reads the
user's own `~/.kube` or data directory, and every `kubectl` and `kind` command
is given its kubeconfig explicitly. Run from the repository root.

## Prerequisites

- The kind cluster of `specs/baseline.md`, "Hiệu năng main", made as section
  0.4 of `specs/tauri-port-runbook.md` describes, its kubeconfig at
  `${TMPDIR%/}/kind-freelens-profile.yaml`.
- The Electron build packaged from the branch,
  `freelens/dist/mac-arm64/Freelens.app` (`pnpm build && pnpm build:app:dir`),
  and the Electron build of `main` packaged the same way for the controls.
- The Tauri build: `pnpm --filter @freelensapp/freelens-tauri tauri:build`.
- `specs/012-main-port-forward/measure-port-forward.mjs`, written in
  implementation (research R10). It creates its own temporary directory,
  prints its path as `workdir=`, makes the namespace `pf-measure` with the
  pod and service `pf-echo` from the CoreDNS image the kind node holds, and
  deletes the namespace at the end; remove the directory afterwards.

## 1. Tests

```bash
cd freelens-tauri/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Expected: every test passes. They cover every row of
[contracts/routes.md](./contracts/routes.md) and
[contracts/wait-until-port-free.md](./contracts/wait-until-port-free.md)
with a fake kubectl, the five existing test cases of research R9, ten
concurrent starts with one kubectl (SC-004), the forwards of a cluster ended
on its disconnect and when it leaves the catalog, and `stop_all` (SC-005).

## 2. The Electron build's answers (SC-003)

```bash
node specs/012-main-port-forward/measure-port-forward.mjs answers "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Expected: a JSON file under `workdir=` with the Electron build's status and
body for a running forward, a stopped one, one whose pod was deleted, one
started again while it runs, a resource that does not exist and a local port
in use. The core's tests assert the same answers; the script prints the
cases where they differ beyond the local ports kubectl chose: none expected.

## 3. Traffic, stop and restart (SC-001, SC-002, SC-011)

```bash
node specs/012-main-port-forward/measure-port-forward.mjs traffic "${TMPDIR%/}/kind-freelens-profile.yaml" 5
```

Expected, in each of 5 runs and for each build: 20 of 20 `GET /health` to the
pod's and the service's local ports answer `OK`; after each stop, the port is
free within 1 s and no kubectl of that forward is left; the restart on the
same local port succeeds and 20 of 20 requests answer again. For the Tauri
build, the forwards come from the two Electron-form entries the script wrote
into the cluster's local storage file before the start, and `pf-restored` is
marked (SC-011).

## 4. Quit, secrets (SC-005, SC-008)

```bash
node specs/012-main-port-forward/measure-port-forward.mjs quit "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
node specs/012-main-port-forward/measure-port-forward.mjs secrets "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Expected: within 2 s of the quit, no `kubectl … port-forward` of the run is
left and both local ports refuse connections; the secret read from the
running kubectl's environment is nowhere in the run's log.

## 5. By hand in the Tauri build (SC-010, User Stories 1 to 3)

Start the Tauri build with a data directory that syncs the kind kubeconfig,
with `KUBECONFIG` empty, and click the cluster. In its frame's Port Forwards
panel:

| Step                                                                                         | Expected                                                                                                  |
| -------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| Start `pod` `pf-measure`/`pf-echo` port `8080`, Local port empty                             | a row Active with a local port; `curl http://localhost:<port>/health` answers `OK`                        |
| Start `service` `pf-measure`/`pf-echo` port `80`, Local port a free port                     | a row Active on that port; `curl` answers `OK`                                                            |
| Start the pod forward again with another local port                                          | the same row, the same local port; one `kubectl … port-forward` for it (`pgrep -fl port-forward`)         |
| Stop the service forward                                                                     | Disabled; the port refuses connections                                                                    |
| Quit, start again, click the cluster                                                         | the pod row Active again, carrying traffic; the service row still Disabled (SC-010)                       |
| Delete the pod (`kubectl --kubeconfig … -n pf-measure delete pod pf-echo`), reopen the panel | as T012 recorded: Disabled once kubectl has ended, Active while it runs; the same as the Electron control |
| Start a forward to a pod that does not exist                                                 | Disabled, with `Failed to forward port <port> to random port`                                             |
| Start with an empty Name or Port                                                             | refused with the failure of a start; no kubectl runs                                                      |
| Disconnect the cluster from the catalog while a forward runs                                 | within 2 s its kubectl is gone and its port is free (SC-005)                                              |
| Edit the local storage file to drop `status` from an entry, reopen the cluster               | the entry is started as Active, as the Electron build does                                                |

Repeat the same steps in the Electron build of `main` with its Port
Forwarding view as the control: every answer and status matches, except the
intended differences of the spec's Assumptions (one kubectl per key under
concurrent starts, forwards ended on a disconnect and at quit, and the
plainer refusals of requests no view sends).

## 6. The Electron build

```bash
pnpm type:check
```

```bash
pnpm test:unit
```

```bash
pnpm test:integration
```

```bash
pnpm biome check
```

```bash
pnpm build && pnpm knip:check
```

Expected: all pass, with no existing test removed or weakened (SC-009). No
file of `freelens/` or `packages/` changes.

## 7. The lists

- The row `wait-until-port-free` of the section "main-port-forward" of
  `specs/002-messaging-for-tauri/contracts/channel-list.md` names the core
  (`src/port_forward/mod.rs`) and its test.
- `specs/004-cluster-frames/contracts/routes.md` has a row for each of the
  three routes, `Clusters`, naming [contracts/routes.md](./contracts/routes.md).
