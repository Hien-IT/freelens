# Quickstart: Main Kube Tools

How to check that the feature works. Every run uses a temporary data directory
that syncs only the kubeconfig of the kind cluster or files made for the run;
nothing here reads the user's own `~/.kube` or data directory, and every
`kubectl` and `kind` command is given its kubeconfig explicitly. Run from the
repository root.

## Prerequisites

- The kind cluster of `specs/baseline.md`, "Hiệu năng main", made as section
  0.4 of `specs/tauri-port-runbook.md` describes, its kubeconfig at
  `${TMPDIR%/}/kind-freelens-profile.yaml`.
- For section 4, a second kind cluster on Kubernetes 1.36, if kind v0.33.0
  has a node image for it, its kubeconfig at
  `${TMPDIR%/}/kind-freelens-136.yaml`:

  ```bash
  kind create cluster --name freelens-136 --image kindest/node:v1.36.0 --kubeconfig "${TMPDIR%/}/kind-freelens-136.yaml"
  ```

  Without that image, the `download` mode uses the fake API server of the
  cargo tests answering `/version` with 1.36.0 (research R13).
- The Electron build packaged from the branch, `freelens/dist/mac-arm64/Freelens.app`
  (`pnpm build && pnpm build:app:dir`), and the Electron build of `main`
  packaged the same way for the controls.
- The Tauri build: `pnpm --filter @freelensapp/freelens-tauri tauri:build`.
- `specs/010-main-kube-tools/measure-kube-tools.mjs`, written in
  implementation (research R13). It creates its own temporary directory,
  prints its path as `workdir=`, and leaves it for inspection; remove it
  afterwards.

## 1. Tests

```bash
cd freelens-tauri/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Expected: every test passes. They cover what needs no real cluster: every row
of [contracts/access.md](./contracts/access.md),
[contracts/kubectl.md](./contracts/kubectl.md) and
[contracts/stack.md](./contracts/stack.md), against the fake API server, a fake
mirror and a fake kubectl, and the bundled kubectl through the listener over
TLS when the payload is present; and each existing test of research R15.

## 2. Answers (SC-001, Stories 1 and 3)

```bash
node specs/010-main-kube-tools/measure-kube-tools.mjs answers "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Expected, for each build: the same answers to the manifests of SC-001 (one
object, several in turn, one that exists, an invalid one, one with `status`,
`resourceVersion` and the last-applied annotation), to `PATCH /api/stack`
with a valid and an invalid body, to a body that is not JSON and one that is
not a string, and to `kubectl-apply-all` and `kubectl-delete-all` with and
without extra arguments and with an unknown cluster; the same objects in the
cluster afterwards. The script prints the differences: none expected but the
application's own paths, and the text of a YAML error (FR-001). It also
prints the message of a kubectl failure with an empty stderr from each build,
to compare the `Command failed:` form (research R8).

By hand, on the Tauri build started with a data directory that syncs the kind
kubeconfig: click the cluster, then in its frame paste two ConfigMaps
separated by `---` into the Create panel and press Create: two lines
`ConfigMap <name> successfully created.`; press Create again: two lines
again (`configured`), as the Electron build's dock shows; paste `kind: [`:
the error. Change the cluster's default namespace in the Electron build's
settings of the same data directory, restart, apply a ConfigMap without a
namespace: it lands in the new namespace.

With text typed in the Create panel and not created, stop the kind container
for longer than the 30 s status check, then start it again: the text is still
there once the cluster is ready again. Press Create with an empty text area,
and with only `# comment` lines: no request reaches the core (its log shows no
`[RESOURCE-APPLIER]` line) and no answer shows. Repeat both on the Electron
build of `main` with the Create Resource dock as the control.

## 3. Applying time (SC-002, Story 5)

```bash
node specs/010-main-kube-tools/measure-kube-tools.mjs apply "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Expected: five runs per build; the medians of the first and of the second
apply, from the mark before the request to the ConfigMap's `ADDED` event, are
no longer for the Tauri build than for the Electron build. Write the figures,
the answer times and the conditions into `specs/baseline.md`.

## 4. The version-matched kubectl (SC-003, SC-004, Story 2)

```bash
node specs/010-main-kube-tools/measure-kube-tools.mjs download "${TMPDIR%/}/kind-freelens-136.yaml"
```

Expected: with a shared download directory setting, the build connected
first downloads `1.36.6` once, the other uses it without downloading, both run
`<dir>/kubectl/1.36.6/kubectl`; for the kind cluster both run
`<dir>/kubectl/1.37.2/kubectl`, a copy of the bundled one, with nothing
downloaded. The digest checks of SC-003 (one byte changed, no pin) are cargo
tests of section 1; by hand, a custom mirror setting that points at a local
server serving a changed file gives the problem
`Failed to download kubectl v1.36.6 (Checksum mismatch …) - using the bundled v1.37.2`
in the log and no file under `1.36.6/`.

## 5. Secrets and ports (SC-007, SC-008, SC-009, Story 4)

```bash
node specs/010-main-kube-tools/measure-kube-tools.mjs secrets "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
BUILDS=tauri node specs/010-main-kube-tools/measure-kube-tools.mjs ports "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Expected: no placeholder credential and no secret in the data directory, the
temporary directory, the log or any answer, as written and in base64; a
request to the listener without the secret, with a wrong one, with an
`Origin`, or for a disconnected cluster reaches no API server (the fake API
server of section 1 counts them); during spec 009's `lists` scenario the core
listens on no port, and after one apply on one `127.0.0.1` port only.

By hand: with the cluster connected and a ConfigMap applied, run
`kubectl --kubeconfig <data>/proxy-kubeconfigs/kubeconfig-<id> get ns` from a
terminal of your own, which has no `FREELENS_PROXY_TOKEN`: it fails, and the
core logs a refusal for the missing secret. Disconnect the cluster: the file
stays, and an apply from the frame gets kubectl's error with
`Cluster <id> is not connected`; delete the cluster: the file and its cache
directory are gone.

## 6. The Electron build

```bash
pnpm build && pnpm type:check && pnpm test:unit && pnpm test:integration && pnpm knip:check
```

Expected: every check passes with no file of the Electron build changed
(FR-025, FR-026, SC-010).
