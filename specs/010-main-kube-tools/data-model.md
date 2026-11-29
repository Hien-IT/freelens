# Data Model: Main Kube Tools

The entities the core keeps for this feature. What persists is the proxy
kubeconfig of each cluster that a tool used and the downloaded kubectl
versions, in the Electron build's places and formats; the rest lives in
memory for one run.

## Access

One per run, in `KubeTools` (research R2, R3).

| Field         | Type                   | Rule                                                                      |
| ------------- | ---------------------- | ------------------------------------------------------------------------- |
| `secret`      | 64 hex characters      | 32 random bytes made at startup; in memory and tools' environments only   |
| `certificate` | PEM and key, in memory | made at startup; self-signed, `cA:true`, SAN `127.0.0.1` and `localhost`  |
| `listener`    | port or none           | none until the first proxy kubeconfig is written; then `127.0.0.1:<port>` |

**Transitions**: `closed` → `listening` on the first `ensure` of a proxy
kubeconfig (FR-017); `listening` until quit. A failure to bind fails that
`ensure` and leaves it `closed` for the next attempt.

## Proxy kubeconfig

One per cluster that a tool needed, in `KubeTools` (R4).

| Field        | Type   | Rule                                                                              |
| ------------ | ------ | --------------------------------------------------------------------------------- |
| `cluster_id` | string | a cluster id of the catalog (spec 008)                                            |
| `path`       | path   | `<data>/proxy-kubeconfigs/kubeconfig-<id>`, `0600`; directory `0700`              |
| `cache`      | path   | `<data>/proxy-kubeconfigs/kubecache-<id>`, `0700`                                 |
| `written`    | bool   | the core wrote it in this run; false at start, so the first `ensure` writes it    |
| `namespace`  | string | the cluster's `defaultNamespace` setting, else the context's namespace, else none |

Content: [contracts/access.md](./contracts/access.md).

**Transitions**:

```text
 absent ── ensure (a tool needs it) ──► written ── file gone ── ensure ──► written
              │                           │
              │ opens the listener        ├── defaultNamespace changes ──► written again
                                          ├── cluster disconnected ──► kept (requests get 503)
                                          └── cluster deleted · leaves the catalog ──► absent (file and cache removed)
```

## Kubectl

One per cluster version asked for; cheap, made on each request as the
Electron build's `createKubectl` makes one (R5, R6).

| Field             | Type   | Rule                                                                                                                 |
| ----------------- | ------ | -------------------------------------------------------------------------------------------------------------------- |
| `kubectl_version` | semver | the map of `versions.json` by `major.minor`, else `major.minor.patch`, else the bundled one                          |
| `url`             | URL    | `<mirror>/v<version>/bin/darwin/arm64/kubectl`                                                                       |
| `dir`             | path   | `<download dir>/<version>`; the download dir is the setting's `kubectl` subdirectory, else `<data>/binaries/kubectl` |
| `path`            | path   | `<dir>/kubectl`                                                                                                      |
| `pin`             | sha256 | `checksums.json[version]["darwin/arm64"]`, or none                                                                   |

## Preparation

One per version directory while it runs, shared by the callers that ask at
once (R6).

| Field       | Type             | Rule                                                                      |
| ----------- | ---------------- | ------------------------------------------------------------------------- |
| `dir`       | path             | the key                                                                   |
| `result`    | shared future    | `true` when the version-matched kubectl is ready                          |
| `phase`     | text or none     | the last phase, replayed to a caller that joins                           |
| `problems`  | list of text     | every problem so far, replayed to a caller that joins                     |
| `listeners` | set of callbacks | `on_phase`, `on_progress`, `on_problem`; removed when their caller leaves |

**Transitions**:

```text
 start ── no pin ──────────────────────────────────────────────► false
   │
   └─ mkdir dir ─ lock (wait: "Waiting for another Freelens process …")
        ├─ version = bundled: link (else copy) bundled in ─ check (no version) ──► true / false
        └─ check existing ── ok ──► true
                         └─ bad/absent ─ download ─ digest = pin? ── no ──► false (nothing left)
                                                              └─ yes ─ chmod, rename ─ check ──► true / false
   every false falls back to the bundled kubectl, with its problem reported; the lock is released
```

## Tool request

A request that reaches the listener (R2); checked in this order, the first
failure answers ([contracts/access.md](./contracts/access.md)):

1. a normalized path;
2. `Host` is `127.0.0.1:<port>`, no `Origin`;
3. `Authorization: Bearer <secret>`;
4. the first path segment names a cluster of the catalog;
5. the cluster is connected;
6. forwarded with the cluster's credentials, the rest of the path to the API
   server; an upgrade joined to the API server's on `101`
   (`specs/005-terminal-pty`, research R11).

## Apply run

One kubectl run of the applier (R8).

| Field    | Type           | Rule                                                                 |
| -------- | -------------- | -------------------------------------------------------------------- |
| `kind`   | enum           | create, patch, apply-all, delete-all                                 |
| `dir`    | path           | `<temp>/<32 hex>`, `0700`, removed when kubectl ends; none for patch |
| `files`  | list of path   | `resource.yaml` for create, `<index>.yaml` for the others, `0600`    |
| `args`   | list of text   | [contracts/stack.md](./contracts/stack.md)                           |
| `env`    | map            | the shell sync's environment, `KUBECACHEDIR`, `FREELENS_PROXY_TOKEN` |
| `output` | stdout, stderr | each at most 1 MiB, as Node's `execFile`                             |

## Kube tools

What a tool or terminal is given (R9; [contracts/kube-tools-api.md](./contracts/kube-tools-api.md)).

| Field         | Type         | Rule                                                                                |
| ------------- | ------------ | ----------------------------------------------------------------------------------- |
| `kubectl`     | path or name | R6; the bare name only when the bundle does not run                                 |
| `helm`        | path         | `helmBinariesPath`, else the bundled helm                                           |
| `path_prefix` | list of path | for a cluster, the version directory when its kubectl is the one in use; else empty |
| `path_suffix` | list of path | the bundled binaries directory                                                      |
