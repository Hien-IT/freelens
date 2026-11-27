---
description: "Task list for spec 010: main kube tools"
---

# Tasks: Main Kube Tools

**Input**: Design documents from `specs/010-main-kube-tools/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/,
quickstart.md

**Tests**: requested. FR-023 and SC-006 ask that the behaviour of the existing
tests of the area hold in tests of the core (research R15), SC-005 asks for a
test of each channel's and route's answer, SC-003 for the digest checks
against a local mirror, and SC-007 and SC-008 for the secret and the
credentials. In each group, a test task comes before the code it tests.

**Organization**: the phases follow the implementation order of plan.md, risk
first, rather than the priority order of spec.md: the dependencies, the lock
and the shared `KubeTools` handle are foundational; then the access through
the application (User Story 4), proven with the bundled kubectl before
anything is built on it; applying and the frame page's Create panel (User
Story 1), measured once; the version-matched kubectl (User Story 2); the
other route and the channels (User Story 3); the kube tools of C15 (User
Story 4); the measurements (User Story 5); and the lists and the Electron
build's checks in the last phase. Every phase ends with the cargo gates.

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
- No test, measurement or manual step reads the user's own `~/.kube` or data
  directory, nor uses `KUBECONFIG` implicitly: each uses a temporary
  directory, `--data-dir`, a user store whose syncs it sets itself, and
  `--kubeconfig` on every `kubectl` and `kind` command.
- No key or certificate file is committed: tests make them at test time, as
  `core/tests/fake_api/mod.rs` does, and use placeholder credentials only.
- A test that needs the bundled kubectl takes it from
  `freelens/binaries/client/darwin/arm64/kubectl` and is skipped, saying so,
  when the file is absent.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: record what the later checks compare against, add the crates of
the plan's Technical Context, and give the fake API server what the tests of
this feature need.

- [x] T001 Record the baseline on the current commit, outside the repository, in the session's scratch directory: the names of the tests `cd freelens-tauri/src-tauri && cargo test -- --list` prints, and the summary of `pnpm test:unit` (test files and tests per project). Nothing is written in the repository. Why: FR-026 requires every existing test to pass unchanged, which T038 compares against. Done: 470 cargo tests listed (469 pass, 1 ignored); `pnpm test:unit`: 593 test files passed, 7287 tests passed, 29 skipped.
- [x] T002 In `core/Cargo.toml`, add hyper's `server` feature beside `client` and `http1`; add `rcgen` with `default-features = false` and its `ring` crypto feature (no `pem`, no `aws_lc_rs`); add `getrandom` at the 0.3.4 that `core/Cargo.lock` already holds. Run `cd freelens-tauri/src-tauri && cargo build && cargo test`. List the packages `git diff core/Cargo.lock` adds and record them in research R2 of `specs/010-main-kube-tools/research.md`, replacing its Unverified note; a package beyond `httpdate`, `rcgen` and `yasna` is recorded with what pulls it in. Why: plan.md's Primary Dependencies; R2 and R3. Done: the build gains `rcgen` 0.14.10, `yasna` and `httpdate`, nothing else (`cargo tree --locked -e normal`); `Cargo.lock` also records rcgen's optional `x509-parser` chain, which is not built; recorded in research R2. `base64` 0.22.1, locked already, became direct too, for the certificate's PEM and the kubeconfig's data.
- [x] T003 [P] Extend `core/tests/fake_api/mod.rs` with what this feature's tests need: an answer served in chunks with a pause the test sets between them, with or without `Content-Length`, and one that drops the connection after some bytes, for the fake mirror; a redirect answer; and `write_fake_kubectl(dir, behaviour)`, which writes an executable `/bin/sh` script that appends its arguments, its working directory, `KUBECACHEDIR` and the SHA-256 of `FREELENS_PROXY_TOKEN` (never the value) to a record file, answers `version --client --output json` with a `gitVersion` the test gives, or with a failure, or with output that is not JSON, and otherwise prints the stdout, stderr and exit code the test gives, the stdout optionally larger than 1 MiB. Why: research R14; the preparation and the applier need a mirror and a kubectl the test controls. Done: `Answer::Paced`, and `fake_kubectl_script`, `write_fake_kubectl`, `kubectl_calls` and `kubectl_commands`; a redirect is `Answer::text(302, "")` with a `location` header.

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: the lock shared with the kubeconfig edits, and the shared handle
of contracts/kube-tools-api.md.

**⚠️ CRITICAL**: no user story work can begin until this phase is complete.

- [x] T004 [P] Write the unit tests of `core/src/foundation/lockfile.rs` for the lock of contracts/kubectl.md, "The lock": the lock directory `<real path>.lock`; a held lock refused at once by `acquire`; one older than 10 s taken over; its mtime touched every 5 s while held (paused time where the file times allow, else short real waits as `core/src/cluster/kubeconfig_edit.rs` tests do); released on drop; and the waiting acquisition: a held lock waited for with 300 retries, 200 ms × 1.5ⁿ up to 2 s, taken once the holder releases it, failing after the retries; the target directory that must exist. Why: research R6. Done, 8 cases in `core/src/foundation/lockfile.rs`.
- [x] T005 Move the lock of `core/src/cluster/kubeconfig_edit.rs` (`STALE`, `TOUCH_EVERY`, `acquire` and what they use) to `core/src/foundation/lockfile.rs` with the single-line header, add the waiting acquisition, and make `kubeconfig_edit.rs` use it. Make T004 pass; the tests of `kubeconfig_edit.rs` pass unchanged in what they assert. Why: research R6; the kubectl preparation takes the same lock as the kubeconfig edits. Done: `kubeconfig_edit.rs` re-exports `Lock` and `HELD` from it; its tests pass unchanged.
- [x] T006 Create `core/src/kube_tools/mod.rs` with the single-line header and the `KubeTools` handle of contracts/kube-tools-api.md, its methods returning a "not available yet" error until the tasks below fill them; build it in `core/src/lib.rs` after `Clusters`, add `kube_tools` to `Core`, and call its `register` where `lib.rs` registers the other routes and channels. Add the bundled kubectl's path, `resources()/arm64/kubectl`, beside `bundled_helm_path` in `core/src/foundation/paths.rs`, with a test like helm's. Run the cargo gates: every test of T001 passes unchanged in what it asserts. Why: every later task hangs on this handle. Done: the methods were filled at once rather than stubbed, the kube tools being written in the same pass; `Environment::bundled_binaries` gives `<resources>/arm64` to helm's path and kubectl's. The routes are added in `run`, beside the `/api-kube/` ones, so `register` became `register_channels` and `register_routes`.

**Checkpoint**: one handle exists for the access, kubectl and the kube tools; the stories can start.

---

## Phase 3: User Story 4 - Tools reach a cluster through the application (Priority: P4), first

**Goal**: a tool the core runs with a proxy kubeconfig reaches that cluster,
and no other, through a loopback listener the core opens on first use, with
the cluster's credentials added by the core and none given to the tool
(FR-014 to FR-018). It comes first because everything that runs kubectl
rests on it, and its risk (rcgen, hyper's server, kubectl's acceptance of the
certificate) is the plan's largest.

**Independent Test**: User Story 4's test of spec.md: the bundled kubectl,
given a proxy kubeconfig and the environment of a tool, reaches the fake API
server with the context's credentials; requests without the secret, for
another cluster or for a disconnected one do not (quickstart.md section 5).

- [x] T007 [P] [US4] Write the unit tests in the `tests` module of `core/src/kube_tools/access.rs`, porting research R15's rows: the comparison of the secret (`pc/main/freelens-proxy/freelens-proxy-token.test.ts`: the same value, a different one of the same length, another length, empty or missing); the cluster from the first path segment and the rest of the path pointed at the API (the loopback case of `get-cluster-for-request.test.ts`); the host and the origin (`allowed-request.test.ts`, its `127.0.0.1` and origin cases); and the secret of data-model.md `Access.secret`: 64 hex characters, different in two handles. Done.
- [x] T008 [P] [US4] Write the unit tests in the `tests` module of `core/src/kube_tools/proxy_kubeconfig.rs`, porting `pc/main/__test__/kubeconfig-manager.test.ts` but its freelens-k8s-proxy cases (research R15): the file and the cache directory at data-model.md `Proxy kubeconfig.path` and `Proxy kubeconfig.cache` with their modes; the content of contracts/access.md, parsed, with the namespace of data-model.md `Proxy kubeconfig.namespace` in each of its three cases; written on the first `ensure` of a run whatever is on disk (data-model.md `Proxy kubeconfig.written`), not again while the file is there, again once it is gone; `clear` resolving at once without a file, removing both, best effort with a warning per failed removal, repeatable; the path logged, the content never. Done.
- [x] T009 [US4] Write `core/tests/kube_tools.rs`, access part, building the core as `core/tests/api_kube.rs` builds it, against the fake API server over TLS with a client certificate and with a token: every row of the checks table of contracts/access.md, each answer with `Cache-Control: no-store`; the forwarded request with the API server's view of it (method, path without the cluster segment, query, body, the filtered headers, the context's credentials, never `Authorization` with the secret, `Cookie` or `Origin`); a streamed answer whose first chunk reaches the client before the server ends it; 30 s and 4 h without a chunk ending a request and a watch (paused time); a `Location` rewritten onto `/<cluster id>`; `500` `Oops, something went wrong.` before the head; the request ended at the fake server when the client closes and when the cluster is disconnected; the token cases of `pc/main/freelens-proxy/freelens-proxy.test.ts` (research R15). Add the life of the proxy kubeconfig of contracts/access.md: no listening socket before the first `KubeTools::proxy_kubeconfig` (data-model.md `Access.listener`); one on `127.0.0.1` after; the file rewritten when the cluster store's `defaultNamespace` changes; kept on a disconnect, its requests getting the `503`; removed with its cache directory on `delete-cluster` and when the catalog drops the cluster. Add the bundled kubectl, run with the proxy kubeconfig and the environment of contracts/stack.md, getting `/version` and a list through the listener (SC-008). Search every log line, answer and file the tests write for the placeholder credentials and the secret, as written and in base64 (SC-007). Done, 13 access cases in `core/tests/kube_tools.rs`. The test client trusts exactly the listener's certificate, since webpki refuses a certificate authority as the server's own certificate (`CaUsedAsEndEntity`) while kubectl's Go verifier accepts it, as it accepts the Electron build's.
- [x] T010 [US4] Create `core/src/kube_tools/access.rs` as research R2 and R3 decide and contracts/access.md says: the secret from `getrandom` (data-model.md `Access.secret`); the certificate from `rcgen` at startup, held in memory (data-model.md `Access.certificate`); the listener bound on `127.0.0.1:0` on the first request for it and kept until quit, HTTP/1.1 over tokio-rustls with ALPN `http/1.1` (data-model.md `Access.listener`); the checks in the order of data-model.md "Tool request"; forwarding through `Clusters::client` and `ClusterClient::send` with the header rules and limits of `core/src/cluster/api_kube.rs`, made `pub(crate)` there with the `Location` rewrite taking its prefix, and the body streamed to the client chunk by chunk; the `[KUBE-TOOLS]` log lines of research R12. Make T007 pass. Why: `api_kube.rs` changes only by exposing its rules, which both routes must share. Done. `api_kube.rs` needed no change: its rules were public already. A forwarded body is read by a task that also stops when the tool's connection goes, so that a watch the tool drops ends upstream at once.
- [x] T011 [US4] Create `core/src/kube_tools/proxy_kubeconfig.rs` as research R4 decides (data-model.md `Proxy kubeconfig.cluster_id`, `Proxy kubeconfig.path`, `Proxy kubeconfig.cache`, `Proxy kubeconfig.written`, `Proxy kubeconfig.namespace`): the content of contracts/access.md written with `serde-saphyr`, the server and certificate from `access.rs`, the context name and namespaces from the catalog's store entry and the kubeconfig; `KubeTools::proxy_kubeconfig` ensuring it and the listener; a `Stores::on_change` listener on the cluster store that rewrites the file of a cluster whose `defaultNamespace` changed and removes the files of a cluster whose entry is gone; a `Catalog::subscribe` listener that removes them on `ClusterRemoved`. Make T008 and T009 pass. Done. The cluster store's listener goes over the files on disk, so a file of an earlier run whose cluster is gone is removed too.
- [x] T012 [US4] Run the cargo gates. Done: fmt, clippy and the cargo tests pass.

**Checkpoint**: the bundled kubectl reaches a cluster through the core, with no credential and no file holding the secret; User Story 4's access works.

---

## Phase 4: User Story 1 - Apply a resource from a cluster view (Priority: P1) 🎯 MVP

**Goal**: `POST /api/stack` from a cluster frame applies the manifest to its
own cluster with the Electron build's arguments, files and answers (FR-001,
FR-004 to FR-006), and the Tauri build's frame page offers it (FR-024). Until
Phase 5, the kubectl it runs is the bundled one, or the user's when
downloading is turned off.

**Independent Test**: User Story 1's test of spec.md: the same manifests
applied from a cluster frame of each build give the same answers and objects
(quickstart.md section 2).

- [x] T013 [P] [US1] Write the unit tests in the `tests` module of `core/src/kube_tools/applier.rs`, with the fake kubectl of T003, porting `pc/main/resource-applier/resource-applier.test.ts` (research R15): apply and patch with the proxy kubeconfig and its cache directory in the arguments and `KUBECACHEDIR`, and no preparation of kubectl apart from getting its path. Add: the fields of FR-001 removed and every other field kept, a manifest that is not one YAML object refused with the core's text (empty, a list, two documents, a scalar, invalid YAML); the temporary directory and files of data-model.md `Apply run.dir` and `Apply run.files` with their modes, removed after a success, a failure and a kubectl that cannot start; the arguments of data-model.md `Apply run.args` for create; the environment of data-model.md `Apply run.env` (the shell sync's variables, `KUBECACHEDIR`, the secret's hash recorded by the fake kubectl); stdout and stderr each cut at 1 MiB with Node's error (data-model.md `Apply run.output`); the error text: stderr when not empty, else the `Command failed:` form of contracts/stack.md. Done. As the Electron build passes a scalar or a list to kubectl after `yaml.load`, only empty, `null`, invalid or multi-document manifests fail before kubectl; contracts/stack.md says so.
- [x] T014 [US1] Write `core/tests/kube_tools.rs`, `POST /api/stack` part, driving the route table as `core/tests/api_kube.rs` does, with the fake kubectl: every row of contracts/stack.md's `POST /api/stack` table, Joi's `400` body byte for byte; the main window refused (spec 004); the cluster taken from the frame's host, never from the body. Done, in `core/tests/kube_tools.rs`.
- [x] T015 [US1] Create `core/src/kube_tools/applier.rs` with create and its route, as research R8 decides and contracts/stack.md says (data-model.md `Apply run.kind`, `Apply run.dir`, `Apply run.files`, `Apply run.args`, `Apply run.env`, `Apply run.output`): the manifest read and written as a generic YAML value with `serde-saphyr`; kubectl run with tokio's `Command`, the path from `KubeTools::kubectl_for`, which until T023 answers `kubectlBinariesPath` when downloading is off and the bundled kubectl otherwise; the proxy kubeconfig from `KubeTools::proxy_kubeconfig`; the `[RESOURCE-APPLIER]` log lines. Add `POST /api/stack` for `Audience::Clusters` in `kube_tools::register`. Make T013 and T014 pass. Done with the version-matched kubectl of T023 at once, rather than an interim answer.
- [x] T016 [US1] Give the frame page `ui/cluster.ts` the Create panel of research R11: once the sidebar shows, a text area and a Create button; the panel is an element of its own, outside `sidebar` and `listArea`, which `applyState` replaces, so that its text and its last answers stay across every `cluster-state-sync`, a disconnect and a reconnect (constitution, Principle V); Create with an empty text area, or with only blanks and comments, sends nothing, as the dock sends nothing; the text split at document separator lines, documents of blanks and comments skipped, one `POST /api/stack` per document with the body `JSON.stringify(document)` and `content-type: application/json`, as the renderer's `apiBase` sends it; `<kind> <name> successfully created.` per success, read from the answer's JSON, else the error text. Add `--scenario=apply` to `core/src/options.rs`, passed to the pages as `--scenario=lists` is (`core/src/lib.rs`, `ui/catalog.ts`): the catalog page clicks the kind cluster, the frame page applies two ConfigMaps with names unique to the run and the label `freelens-measure=apply`, posting a mark with the wall clock before each request and at each answer (research R13). Build the pages with `pnpm --filter @freelensapp/freelens-tauri tauri:ui`. Done: the panel is shown while the cluster is ready and hidden otherwise, never rebuilt, so its text stays; `--scenario=apply` became `Scenario::Apply`, whose flag the pages read, and the scenario of the lists alone disconnects after 70 s.
- [x] T017 [US1] Write `specs/010-main-kube-tools/measure-kube-tools.mjs`, with the single-line Freelens header, its common part as `specs/009-main-cluster-connection/measure-connection.mjs` has it (a temporary directory printed as `workdir=`, a user store that syncs only the kind kubeconfig, the Electron build over CDP, the Tauri build with `--data-dir`) and a first version of the mode `apply` of research R13: a `kubectl --kubeconfig … get configmaps --watch` started first, recording each `ADDED` with the wall clock; the Tauri build under `--scenario=apply`; the Electron build with the same `fetch` evaluated in its cluster frame after recording the mark. Run it three times per build on the kind cluster of `specs/baseline.md` and record the medians in research R13 of `specs/010-main-kube-tools/research.md`. A Tauri median above the Electron one reopens research R2 and R8 before Phase 5. Done: the first runs gave Electron 743 and 106 ms, Tauri 734 and 104 ms, then five each 599 and 106 ms against 713 and 102 ms: the first apply was slower in the Tauri build. Research R6 found why (the first run of a freshly copied kubectl) and the core now hard links the bundled kubectl; recorded in research R6 and `specs/baseline.md`.
- [x] T018 [US1] Run the cargo gates. Done: fmt, clippy and the cargo tests pass.

**Checkpoint**: a manifest applied from the Tauri build's frame page exists in the cluster, with the Electron build's answer; the MVP works.

---

## Phase 5: User Story 2 - A kubectl of the cluster's version, verified (Priority: P2)

**Goal**: the kubectl run for a cluster is the version-matched one, prepared
once per version under the shared lock, downloaded through the application's
proxy setting and put in place only when its digest matches its pin (FR-007
to FR-013).

**Independent Test**: User Story 2's test of spec.md: clusters of the bundled
version, of a pinned version and of one without a pin, and mirrors that serve
the right file, a changed one, a short one and nothing, give the Electron
build's kubectl, files and reports (quickstart.md section 4).

- [x] T019 [P] [US2] Write the unit tests of `download_binary` in the `tests` module of `core/src/foundation/download.rs`, porting the cases of `pc/main/fetch/download-binary.test.ts` that research R15 names, against the fake mirror of T003: progress increasing up to the total, no total without `Content-Length`, a body dropped mid-way failing rather than panicking, no progress for the stall limit aborting before the head and between chunks with the text of contracts/kubectl.md, a slow download that keeps making progress not aborted (paused time); and a non-2xx answer failing with its status text, a redirect followed, the `httpsProxy` setting used through a CONNECT proxy as `download-json`'s tests use one. Done, 9 cases in `core/src/foundation/download.rs`.
- [x] T020 [US2] Add `download_binary(url, progress, stall)` to `core/src/foundation/download.rs` on its private connection, proxy and trust code, as research R7 decides. Make T019 pass. Why: the download of `download-json` collects the body with an overall limit only. Done: `get` now opens with `open`, which `download_binary` shares.
- [x] T021 [P] [US2] Write the unit tests in the `tests` module of `core/src/kube_tools/kubectl.rs` for "The version" table of contracts/kubectl.md (data-model.md `Kubectl.kubectl_version`): a mapped minor, the bundled minor, an unmapped one, a pre-release tag dropped, no version, an unparseable one; the pin of `darwin/arm64` and none (data-model.md `Kubectl.pin`); the URL for the default mirror, a custom one with trailing slashes and an empty custom one (data-model.md `Kubectl.url`); the version directory and path with and without the `downloadBinariesPath` setting (data-model.md `Kubectl.dir`, `Kubectl.path`); and that the embedded `versions.json`, `checksums.json` and bundled version are those of `packages/kubectl-versions/build/` and `freelens/package.json` at this commit. Done, in `core/src/kube_tools/kubectl.rs`, the embedded pin of the bundled kubectl checked against `freelens/binaries.lock.json`.
- [x] T022 [P] [US2] Write `core/tests/kube_tools.rs`, kubectl part, porting the `downloadKubectl`, `ensureKubectl` and `getPath` groups of `pc/main/kubectl/kubectl.test.ts` but the init scripts (research R15), against the fake mirror and fake kubectl binaries of T003 served as the download: the pin matched and the file made executable; a changed byte, an empty body, a failure and a stall leaving nothing under the version directory and an existing kubectl untouched; no request to the mirror for a version without a pin, and the version directory still made; each problem of contracts/kubectl.md reported once to each caller, nothing reported when everything works; two callers at once downloading once and both getting the version-matched path (data-model.md `Preparation.result`), a caller joining late getting the phase and the problems so far (data-model.md `Preparation.phase`, `Preparation.problems`); a second process holding the lock, made by the test as proper-lockfile makes it, waited for with the waiting phase and its download used; the verification phase once, before the downloaded binary first runs; downloading turned off giving `kubectlBinariesPath` or the bundled kubectl with no request; a bundled kubectl that does not run giving the bare name with its problem, or a refusal when asked; the bundled version copied into its version directory and nothing downloaded; a kubectl of `<v>` already in place used without a request to the mirror; one that answers another `gitVersion`, one that fails, and one whose output is not JSON deleted and downloaded again; the bundled kubectl and a `kubectlBinariesPath` file never deleted, whatever their check says; a `<path>.download-<hex>` left by an interrupted run neither used nor in the way: `<path>` stays absent until a download matches its pin, and the next preparation downloads afresh (spec.md, edge case "The Tauri build quits in the middle of a download"). Done, 17 cases in `core/tests/kube_tools.rs`; the mismatch that keeps an existing kubectl calls `Kubectl::download` directly, as the Electron test calls `downloadKubectl`.
- [x] T023 [US2] Create `core/src/kube_tools/kubectl.rs` as research R5 and R6 decide and contracts/kubectl.md says (data-model.md `Kubectl.kubectl_version`, `Kubectl.url`, `Kubectl.dir`, `Kubectl.path`, `Kubectl.pin`; `Preparation.dir`, `Preparation.result`, `Preparation.phase`, `Preparation.problems`, `Preparation.listeners`): the three files embedded with `include_str!`; the version from the cluster store entry's `metadata.version`; the path; the shared preparations keyed by version directory; the check, the copy of the bundled kubectl, the download with its temporary file, digest, mode and rename; the lock of `core/src/foundation/lockfile.rs`; the reports and the `[KUBECTL]` log lines. `KubeTools::kubectl_for` now answers from it, replacing T015's interim answer. Make T021 and T022 pass, and T013 and T014 still. Done.
- [x] T024 [US2] Run the cargo gates. Done: fmt, clippy and the cargo tests pass.

**Checkpoint**: each cluster gets the Electron build's kubectl, downloaded only when pinned and kept only when its digest matches.

---

## Phase 6: User Story 3 - The core answers every channel and route of main-kube-tools (Priority: P3)

**Goal**: `PATCH /api/stack`, `kubectl-apply-all` and `kubectl-delete-all`
answer as the Electron build's main side does (FR-002 to FR-004).

**Independent Test**: User Story 3's test of spec.md: each channel and route
sent with the same input to both builds gives the same answer and leaves the
cluster the same (quickstart.md section 2).

- [x] T025 [P] [US3] Write `core/tests/kube_tools.rs`, patch and channels part, with the fake kubectl: every row of contracts/stack.md's `PATCH /api/stack` table, Joi's `400` body byte for byte for each rule (`name` missing, `kind` not a string, `ns` not a string, `patch` not an array, an element without `op`, an unknown key); the arguments with and without `ns`; every row of its channels table, through `messaging::routes::handle` from a cluster frame and from the main window: another cluster named by a frame refused and logged, the unknown cluster's error, `-o json` added for apply without `extraArgs` and nothing added for delete, the error after `.yaml": ` and the message when stderr has none; the `<index>.yaml` files with their modes, removed afterwards. Done.
- [x] T026 [US3] Add patch, apply-all and delete-all to `core/src/kube_tools/applier.rs` (data-model.md `Apply run.kind`, `Apply run.args`), `PATCH /api/stack` and the two channels to `kube_tools::register`, the frame rule taken from `own()` of `core/src/cluster/channels.rs`, made `pub(crate)` there. Make T025 pass. Why: `channels.rs` changes only by exposing the rule both areas apply. Done.
- [x] T027 [US3] Run the cargo gates. Done: fmt, clippy and the cargo tests pass.

**Checkpoint**: every channel and route of main-kube-tools is answered by the core.

---

## Phase 7: User Story 4 - The kube tools of C15 (Priority: P4)

**Goal**: the kubectl, helm and environment C15 describes, for a cluster or
for none, ready for spec 005 (FR-019, FR-020).

**Independent Test**: the tests of this phase; spec 005 is the first caller.

- [x] T028 [P] [US4] Write the unit tests in the `tests` module of `core/src/kube_tools/env.rs`, porting `pc/main/kube-tools/kube-tools.test.ts` and `pc/main/freelens-proxy/with-freelens-proxy-credential-env.test.ts` but their Windows cases (research R15): no empty `PATH` entry without a `PATH`; the proxy kubeconfig, its cache and the secret for a cluster; no secret without a cluster; a child process getting the composed `PATH`; the base environment left unchanged; and research R9's rules: every `kubeconfig` key removed whatever its case for a cluster only, `DEBUG` removed, `HTTPS_PROXY` set only when given, `NO_PROXY` with `localhost,127.0.0.1` first. Add `without_cluster` and `for_cluster` (data-model.md `Kube tools.kubectl`, `Kube tools.helm`, `Kube tools.path_prefix`, `Kube tools.path_suffix`): `kubectlBinariesPath` only when downloading is off, `helmBinariesPath` else the bundled helm, the version directory in front only when its kubectl is the one in use, the bundled directory last; `for_cluster` refusing a cluster not in the catalog and one not connected without connecting it (FR-020). Done, 11 cases in `core/src/kube_tools/env.rs`.
- [x] T029 [US4] Create `core/src/kube_tools/env.rs` and fill `KubeTools::without_cluster`, `for_cluster` and `environment` as research R9 decides (data-model.md `Kube tools.kubectl`, `Kube tools.helm`, `Kube tools.path_prefix`, `Kube tools.path_suffix`); make the applier take its environment from `environment` so that the secret is put into an environment in one place only (contracts/kube-tools-api.md). Make T028 pass, and T013 still. Done: `env::with_access` is the one place the secret enters an environment, used by the applier and by `compose`.
- [x] T030 [US4] Run the cargo gates. Done: fmt, clippy and 580 cargo tests pass (the 470 of T001, none gone, and 110 new).

**Checkpoint**: another core area can run kubectl or helm against a cluster with one call.

---

## Phase 8: User Story 5 - As fast as the Electron build (Priority: P5), and the end-to-end checks

**Goal**: the figures of the success criteria, measured on the kind cluster
with both builds (SC-001, SC-002, SC-004, SC-007, SC-009).

**Independent Test**: quickstart.md sections 2 to 5.

- [x] T031 [US5] Complete `specs/010-main-kube-tools/measure-kube-tools.mjs` with the modes `answers`, `download`, `ports` and `secrets` of research R13, and the five runs of `apply`. For `download`, try `kind create cluster --name freelens-136 --image kindest/node:v1.36.0 --kubeconfig "${TMPDIR%/}/kind-freelens-136.yaml"` first and fall back to a fake API server answering `/version` with 1.36.0 when kind has no such image; record which in quickstart.md's prerequisites. Done. `download` fakes the cluster of Kubernetes 1.36.0 with a small API server of the script, so that no second kind cluster is needed; the Electron build's log is not read, since it shares the user's own log directory, and the file's inode tells which build put it in place.
- [x] T032 [US5] Run `apply`, five runs per build, on the kind cluster, and write the medians of the first and second apply, the answer times and the conditions into `specs/baseline.md`, in a section "Kube tools (spec 010)" written in Vietnamese like the file's other sections, with its "Đo lại" commands. A Tauri median above the Electron one fails SC-002: reopen research R2 and R8. Done: medians 438 against 621 ms for the first apply and 98 against 109 ms for the second; SC-002 met. Written into `specs/baseline.md`.
- [x] T033 [US1] Run `answers` and compare: no difference but the application's paths and the YAML error's text. Settle the two Unverified points of research R8 and contracts/stack.md, the `Command failed:` form and the text of a body that is not JSON (contracts/stack.md, Inference), from what the Electron build answers; correct the core, its tests and the documents where they differ. Done: the Electron build gave every answer the core's tests assert, the Joi bodies byte for byte, and `Oops, something went wrong.\nError: Invalid request payload JSON format` for a body that is not JSON; Node's `execFile` writes `Command failed: <file> <args>\n`. The paths of the manifests differed (`/private/var/…`, tempy's real path), so the core now takes the real path of the temporary directory too. Only the YAML error's text differs, as FR-001 allows. The `answers` mode runs the Electron build alone: the Tauri pages take no script from outside, and the core's tests assert the same cases.
- [x] T034 [US2] Run `download`; check that one build downloads `1.36.6` once, the other uses it, both run the same files, and the kind cluster's `1.37.2` is a copy of the bundled kubectl; record the result in `specs/baseline.md`. Done, both ways: the build run first downloads `1.36.6` from `dl.k8s.io`, the other uses it unchanged; the digest equals the pin.
- [x] T035 [US4] Run `secrets` and `ports` (SC-007, SC-009): no placeholder credential or secret anywhere; no listening port during spec 009's `lists` scenario, one on `127.0.0.1` after an apply; record the result in `specs/baseline.md`. Done: no listening socket during the lists scenario, one on `127.0.0.1` after an apply; no credential of the kind kubeconfig found.
- [x] T036 [US4] Do the manual steps of quickstart.md sections 2 and 5 on the Tauri build, including the empty text and the cluster stopped while text is typed, and the same steps on the Electron build of `main` as the control; record anything that differs in research R13. Done by hand on the Create panel, with the same results on both builds (research R13); the control was the Electron build of this branch, whose sources differ from `main` by one test file only. The steps that need no window are cargo tests in core/tests/kube_tools.rs: the bundled kubectl without the secret reaches nothing, a disconnect keeps the file with a 503, the default namespace and a delete reach the file.

**Checkpoint**: every success criterion has its figure or its check.

---

## Phase 9: Polish & Cross-Cutting Concerns

- [x] T037 [P] Update the section "main-kube-tools" of `specs/002-messaging-for-tauri/contracts/channel-list.md`: both rows answered by the core in spec 010, in the columns the list requires (FR-021). Done.
- [x] T038 [P] Add the rows `POST /api/stack` and `PATCH /api/stack` (`Clusters`) to the table of `specs/004-cluster-frames/contracts/routes.md`, answered by contracts/stack.md of spec 010 (FR-021). Done.
- [x] T039 Run the Electron build's checks: `pnpm build && pnpm type:check && pnpm test:unit && pnpm test:integration && pnpm knip:check`; compare `pnpm test:unit` with T001; check with `git diff --stat main -- freelens packages` that no file of the Electron build changed (FR-025, FR-026, SC-010). Done: `pnpm build`, `pnpm type:check`, `pnpm test:unit` (593 files, 7287 passed, 29 skipped, as T001), `pnpm test:integration` (4 files passed, 1 skipped, as spec 009 left it) and `pnpm knip:check`, which needed `shasum`, run by the measurement script, among the binaries taken from the machine in `knip.jsonc`; no file of the Electron build changed.
- [x] T040 Review SC-005 and SC-006: each channel and route of main-kube-tools has a test of its answer in `core/tests/kube_tools.rs` (T014, T025), and each row of research R15 a passing core test in the file it names; add what is missing. Done: every row of research R15 has its core test (the architecture without a pin is a unit case of the version table), and each route and channel its table test; nothing was missing.
- [x] T041 Run the cargo gates, and `pnpm biome check` and `trunk check` on the changed files. Done: fmt, clippy and 580 cargo tests (1 ignored, as before); `pnpm biome check` and `trunk check` of the changed files pass.

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: none; T002 before any Rust task, T003 before the tests that use the fake mirror and kubectl.
- **Foundational (Phase 2)**: after Setup; blocks every story.
- **US4 access (Phase 3)**: after Phase 2.
- **US1 (Phase 4)**: after Phase 3, which gives it the proxy kubeconfig.
- **US2 (Phase 5)**: after Phase 2 for T019 to T022; T023 after T015, whose interim answer it replaces.
- **US3 (Phase 6)**: after Phase 4, whose applier it extends.
- **US4 kube tools (Phase 7)**: after Phase 5, since `for_cluster` uses the preparation.
- **US5 and checks (Phase 8)**: after Phases 4 to 7.
- **Polish (Phase 9)**: after Phase 8.

### User Story Dependencies

- US4 (the access) has no story dependency; US1 depends on it; US2 depends on
  nothing but the handle and replaces US1's interim kubectl; US3 depends on
  US1's applier; US4's kube tools depend on US2; US5 measures all of them.

### Within Each Story

- Tests before the code they test; the module before its route or channel;
  the cargo gates last.

### Parallel Opportunities

- T003 beside T002 once the crates build.
- T004 beside T006.
- T007 and T008 together; T013 beside T014's writing; T019, T021 and T022
  together; T025 alone; T028 beside T029's start.
- T037 and T038 together.

---

## Parallel Example: User Story 2

```text
Task: "T019 [P] [US2] unit tests of download_binary in core/src/foundation/download.rs"
Task: "T021 [P] [US2] unit tests of the version table in core/src/kube_tools/kubectl.rs"
Task: "T022 [P] [US2] kubectl part of core/tests/kube_tools.rs"
```

---

## Implementation Strategy

### MVP First

1. Phases 1 and 2.
2. Phase 3: the access, proven with the bundled kubectl.
3. Phase 4: applying from the frame page, measured once (T017).
4. **Stop and validate**: quickstart.md section 2 by hand, User Story 1's
   independent test.

### Incremental Delivery

1. The access, then applying: the MVP.
2. The version-matched kubectl.
3. The patch route and the channels.
4. The kube tools of C15.
5. The measurements, the lists and the Electron build's checks.
