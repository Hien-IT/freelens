---
description: "Task list for spec 012: main port forward"
---

# Tasks: Main Port Forward

**Input**: Design documents from `specs/012-main-port-forward/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/,
quickstart.md

**Tests**: requested. FR-018 and SC-007 ask that the behaviour of the
existing tests of the area hold in tests of the core (research R9), SC-006
asks for a test of each route's and the channel's answer, SC-004 and SC-005
for tests of concurrent starts, a disconnect and the quit, and SC-008 for
the log. In each group, a test task comes before the code it tests.

**Organization**: the phases follow the priority order of spec.md, which is
also the plan's implementation order: the risk check of the real kubectl
through the access and the parsing of the requests are foundational; then
starting a forward (User Story 1); stopping it, the free-port wait and the
end of forwards on a disconnect and at quit (User Story 2); getting a
forward and the Port Forwards panel (User Story 3); the lists, the Electron
build's answers and the review of the tests (User Story 4); and the
comparisons on the kind cluster and the Electron build's checks in the last
phase. Every Rust phase ends with the cargo gates.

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
- **The kind kubeconfig**: `${TMPDIR%/}/kind-freelens-profile.yaml`, the
  cluster of quickstart.md's prerequisites.
- Every command runs from the repository root unless it starts with `cd`.
- No test, measurement or manual step reads the user's own `~/.kube` or data
  directory: each uses a temporary directory under `$TMPDIR`, a user store
  it writes itself, `KUBECONFIG=""` where a process could read it, and the
  kind kubeconfig passed explicitly with `--kubeconfig` to every kubectl.
- A test never changes the process environment of the test binary
  (`std::env::set_var`).

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: record what the later checks compare against, and the fakes
the tests share.

- [x] T001 Record the baseline on the current commit, outside the repository, in the session's scratch directory: the commit hash, the names of the tests `cd freelens-tauri/src-tauri && cargo test -- --list` prints, and the summary of `pnpm test:unit` (test files and tests per project). Nothing is written in the repository. Why: FR-020 requires every existing test to pass unchanged, and T033 compares against this; the commit hash is the base of its `git diff`. Done: commit `40bb4e4ce` with the uncommitted work of spec 005 in the tree, so T032 compares `git diff -- freelens packages` with a snapshot of that diff (SHA-1 `4d2650105557…`, 7 paths) rather than with the commit; 688 cargo tests listed; `pnpm test:unit`: 594 test files passed, 7290 tests passed, 29 skipped.
- [x] T002 [P] In `core/tests/fake_api/mod.rs`, add a fake kubectl for port forwards, as research R9 decides: `write_fake_port_forward_kubectl(dir, name) -> PathBuf`, a script with the single-line header comment that first records its call in the same files and format as `fake_kubectl_script` does (so that `kubectl_calls(dir, name)` reads it: arguments, `KUBECACHEDIR`, the SHA-256 of `FREELENS_PROXY_TOKEN`, the mark), then reads the mode file `<dir>/<name>.mode` (missing means `listen`) and acts: `listen` takes the local part of its last argument `<local>:<port>`, or, when it is empty or `0`, the port in `<dir>/<name>.port`, prints `Forwarding from 127.0.0.1:<p> -> <port>` and `Forwarding from [::1]:<p> -> <port>`, and `exec /usr/bin/nc -lk 127.0.0.1 <p>`; `silent` prints nothing and sleeps 60 s; `exit` prints the first line and exits 0; `fail` writes `error: pods "x" not found` to standard error and exits 1. Add `set_port_forward_mode(dir, name, mode)` and `free_port() -> u16` (binds `127.0.0.1:0`, reads the port, closes). Why: research R9; the forwards need a kubectl that listens, which `fake_kubectl_script` does not. Done: `record_call` is shared with `fake_kubectl_script`; the fake also writes `name.pid.<n>` (`port_forward_pids`) and has a mode `late` (half a second, then `listen`) for the tests of a request during a start; `nc` runs with `-d`, so that it does not read standard input.
- [x] T003 [P] Create `core/tests/fixtures/port-forward/pf-echo.yaml` as research R10 decides: the namespace `pf-measure`; a ConfigMap `pf-echo` whose `Corefile` is `.:1053 {\n    health :8080\n}`; a pod `pf-echo` labelled `app: pf-echo`, image `${COREDNS_IMAGE}`, `imagePullPolicy: IfNotPresent`, args `["-conf", "/etc/coredns/Corefile"]`, the ConfigMap mounted at `/etc/coredns`, container port 8080 named `http`; a service `pf-echo` of port 80 targeting 8080. `${COREDNS_IMAGE}` is replaced by whoever applies it with the image of `kubectl --kubeconfig <kind> -n kube-system get deployment coredns -o jsonpath='{.spec.template.spec.containers[0].image}'`. Why: one workload for the core's kind test and the measurement script, with no image pull. Done: applied on the kind cluster with `registry.k8s.io/coredns/coredns:v1.14.6`, Ready in seconds; `GET /health` through kubectl's port-forward answers `OK`.

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: prove that kubectl's port-forward passes through the access of
spec 010 before anything is built on it, and parse the requests every route
reads.

**⚠️ CRITICAL**: no user story work can begin until this phase is complete.

- [x] T004 Write the ignored test `the_bundled_kubectl_forwards_through_the_access_on_kind` in a new `core/tests/port_forward.rs` with the single-line header, run by hand with `FREELENS_KIND_KUBECONFIG=<the kind kubeconfig> cargo test --test port_forward -- --ignored`: skip with a message when the variable or the bundled kubectl (`../../freelens/binaries/client/darwin/arm64/kubectl`, as `core/tests/kube_tools.rs` names it) is missing; build a core as `core()` of `core/tests/kube_tools.rs` does, with a user store syncing only the kind kubeconfig and the bundled kubectl copied into the bundled directory; apply T003's manifest with the bundled kubectl and `--kubeconfig <kind>` and wait for the pod to be Ready; activate the cluster; take `tools.proxy_kubeconfig(id)` and `env::with_access(shell, cache, secret)`; run the bundled kubectl's `port-forward -n pf-measure pod/pf-echo 0:8080` with that kubeconfig, cache directory and environment; read its first `Forwarding from` line; send `GET /health` to the reported port and expect `OK`; end kubectl; delete the namespace. Run it. If it fails, stop and record the cause in research R3 of `specs/012-main-port-forward/research.md` before going on. If the pod of T003 does not become Ready within 60 s, record the image it used and the pod's events in research R10 of the same file, and choose another image already on the kind node there, before going on. Why: plan.md, implementation order 1; port-forward is the first long-lived upgrade through the access besides the terminal's attach. Done: `the_bundled_kubectl_forwards_through_the_access_on_kind` passes. A first run read nothing through the forward: the test's blocking `GET /health` held the only thread of `#[tokio::test]`, on which the access runs; the test runs multi-threaded and reads off the runtime's threads now. kubectl 1.37.2 negotiates the WebSocket tunnel (`SPDY/3.1+portforward.k8s.io`) through the access.
- [x] T005 Write the unit tests of the request parsing in the `tests` module of a new `core/src/port_forward/mod.rs`, as research R2 and contracts/routes.md "The request" say: JavaScript `Number` of a query value (`"80"`, `" 80 "`, `""`, a missing value, `"0x50"`, `"1e2"`, `"80.5"`, `"abc"`, `"Infinity"`), printed back as JavaScript prints it (`80`, `0`, `NaN`, `80.5`); the path after the prefix split into three percent-decoded segments (`a/b/c`, `a%2Db/pod/c`, an invalid UTF-8 escape and two or four segments give none); the start request (data-model.md `Start request.port`, data-model.md `Start request.forward_port`, data-model.md `Start request.address`): `port` refused unless an integer from 1 to 65535, `forwardPort` `0` unless an integer from 1 to 65535, `address` with every whitespace character removed and `localhost` when missing; and a namespace, kind or name that is empty or begins with `-` refused. These tests fail until T006. Done: in `core/src/port_forward/mod.rs`.
- [x] T006 Create `core/src/port_forward/mod.rs` with the single-line header and a module comment naming `specs/012-main-port-forward`: the parsing of T005 (data-model.md `Start request.port`, data-model.md `Start request.forward_port`, data-model.md `Start request.address`); `Key` (data-model.md `Key.cluster`, data-model.md `Key.kind`, data-model.md `Key.namespace`, data-model.md `Key.name`, data-model.md `Key.port`), the cluster always taken from the view; and `PortForwards` with `new` and `with_timing` as contracts/core-api.md declares, holding the kube tools, the log, the timing and an empty map, cheap to clone. Create `core/src/port_forward/kubectl.rs` with the single-line header and `Timing` with its `Default` (data-model.md `Timing.report`, data-model.md `Timing.listen`, data-model.md `Timing.retry`). Add `pub mod port_forward;` to `core/src/lib.rs`, `pub port_forwards: port_forward::PortForwards` to `Core`, and create it in `build()` right after `KubeTools`. Add `pub fn bundled_kubectl(&self) -> &Path` to `KubeTools` in `core/src/kube_tools/mod.rs`, returning `Preparer::bundled_path()`. Make T005 pass and run the cargo gates. Why: research R1; the accessor is the one change of `kube_tools`. Done: the parsing, `Key`, `PortForwards`, `Timing`, the wiring in `core/src/lib.rs`, `KubeTools::bundled_kubectl()`; `kube_tools::respond` became `pub(crate)` so that the routes answer with the same helper. The cargo gates pass.

**Checkpoint**: kubectl's port-forward reaches the kind cluster through the
access, and every route can parse its request.

---

## Phase 3: User Story 1 - Reach a pod or a service through a local port (Priority: P1) 🎯 MVP

**Goal**: `POST /api/pods/port-forward/…` starts a forward to a pod or a
service with the Electron build's answers, one kubectl per key (FR-001 to
FR-006, FR-012, FR-013).

**Independent Test**: User Story 1's test of spec.md: T012 on the kind
cluster, and quickstart.md section 3 once T028 exists.

- [x] T007 [P] [US1] Write the unit tests of one forward's start in the `tests` module of `core/src/port_forward/kubectl.rs`, with `Timing` shortened (data-model.md `Timing.report`, data-model.md `Timing.listen`, data-model.md `Timing.retry`): the report line of research R4 read from `Forwarding from 127.0.0.1:8080 -> 80`, `Forwarding from [::1]:8080 -> 80` and `FORWARDING FROM 127.0.0.1:8080 -> 80`, not from a line that only contains it; the wait until the port answers against a real `TcpListener` bound after 300 ms (succeeds), never bound (fails at `listen`), and an address that cannot be resolved (fails at once with its error); a process whose standard output closes before the report fails at once, well before `report`. Done: 7 cases in `core/src/port_forward/kubectl.rs`.
- [x] T008 [US1] In `core/src/port_forward/kubectl.rs`, implement the start of one forward as research R3 and R4 decide and contracts/routes.md "What a start runs" says: spawn the kubectl it is given with the arguments in the Electron build's order, the environment it is given, standard input null, standard output and standard error piped; read standard output by lines until the report matches or `report` passes; then read the rest of standard output and all of standard error until they close, in tasks of their own, dropping the text; connect to the reported port on the first address of the request every `retry`, a refused connection retried and any other error failing, until `listen` passes; on any failure `SIGKILL` the child and reap it; on success return the local port, the child and its process id. Make T007 pass. Done. A kubectl that ends while its port is awaited fails the start at once too (a `select!` on the child), found by T009's `exit` case; research R4 records it.
- [x] T009 [P] [US1] Write the start part of `core/tests/port_forward.rs`, with a harness built as `core()` of `core/tests/kube_tools.rs` builds its core (catalog, `Clusters`, `KubeTools::with` and the routes), with T002's fake as the bundled kubectl, `PortForwards::with_timing` with short limits, and requests sent through `Routes::handle` from the cluster's host: `runs_kubectl_with_the_proxy_kubeconfig_and_its_cache_directory` (research R9's first row): a `POST` without a local port answers `200` `{"port":<the fake's port>}` with `Content-Type: application/json` and `Cache-Control: no-store`, and the recorded call has the arguments of contracts/routes.md "What a start runs", `KUBECACHEDIR` and the SHA-256 of the access's secret; a chosen local port is passed and answered; a missing `address` gives `--address localhost`, `address=127.0.0.1, ::1` gives `127.0.0.1,::1`; a `POST` of a running key with another `forwardPort` and `address` answers the same port with no second call; ten concurrent `POST`s of one key make one call and give ten equal answers (SC-004); `kills_kubectl_and_lists_nothing_when_kubectl_never_says_which_port_it_forwards` (research R9's second row): mode `silent` answers `400` `{"message":"Failed to forward port 80 to random port"}`, the fake's process is gone, and a later `POST` makes a new call; with a chosen local port the message ends `to <port>`; modes `exit` and `fail` answer the same failure, `exit` well before `report`; `port=abc` answers `400` `{"message":"Failed to forward port NaN"}`, and an empty or `-`-leading name the same with its port, with no call; three or four path segments, and every method from the main window, answer `404`; the log has the lines of contracts/routes.md "The log" and no line holds the secret (SC-008). These tests fail until T010. Done: 9 cases in `core/tests/port_forward.rs`, under the names of research R9 for the two existing cases, plus a percent-encoded name.
- [x] T010 [US1] In `core/src/port_forward/mod.rs`, implement the slots and the start as research R5 decides (data-model.md `Slot.local_port`, data-model.md `Slot.stop`): one `std::sync::Mutex` over a map from `Key` to `Starting(Shared<…>)` or `Running(Forward)`; a `POST` of a `Running` key answers its port, of a `Starting` key joins the shared future, of a free key inserts `Starting` with a shared future that builds the proxy kubeconfig and the environment as `run_parts` of `core/src/kube_tools/mod.rs` does (the shell sync's environment through `env::with_access`) but with `KubeTools::bundled_kubectl()`, calls T008's start, and on success replaces the slot with `Running` and spawns the reaper that waits for the child, marks the forward ended under the map's lock and removes the slot if it still holds that forward; on failure removes the slot; the answers and log lines of contracts/routes.md; `register_routes` adding `POST /api/pods/port-forward/` for `Audience::Clusters`. In `run()` of `core/src/lib.rs`, call `core.port_forwards.register_routes(&mut routes)` right after `kube_tools::register_routes`. Make T009 pass. Done. The forward keeps no address, which nothing reads once kubectl listens; data-model.md lists `stop` in its place. A stop wakes the reaper, which owns the process, with a `Notify` (research R6).
- [x] T011 [US1] Run the cargo gates in `freelens-tauri/src-tauri`. Done: fmt, clippy, and the tests of the area pass.
- [x] T012 [US1] Extend T004's ignored test with the route: through `Routes::handle` of a core with `PortForwards`, start a forward to `pod/pf-echo` port 8080 without a local port and to `service/pf-echo` port 80 on a `free_port()`, send 20 `GET /health` to each local port, and expect 20 `OK` each (SC-001 in the core). Then delete the pod while its forward runs, and record in research R4 of `specs/012-main-port-forward/research.md` whether the bundled kubectl ends within 10 s, and how long it takes. Run it by hand as T004 says. Done: the pod without a local port and the service on a chosen one answer 20 of 20 `GET /health` with `OK` through the route. After its pod was deleted, kubectl did not end within 10 s; by hand, it was still running 60 s later and ended only at the next connection, with `lost connection to pod`. Research R4 records it.

**Checkpoint**: a forward to a pod and to a service carries traffic in the
core; User Story 1 works.

---

## Phase 4: User Story 2 - Stop a forward and free its local port (Priority: P2)

**Goal**: `DELETE` stops a forward as the Electron build does,
`wait-until-port-free` answers as it does, and the core ends every forward
on its cluster's disconnect and at quit (FR-008 to FR-011).

**Independent Test**: User Story 2's test of spec.md: T015, and
quickstart.md sections 3 and 4 once T028 exists.

- [x] T013 [P] [US2] Write the unit tests of the free-port check in the `tests` module of `core/src/port_forward/kubectl.rs`, against real sockets: a port nothing listens on answers at once; a `TcpListener` dropped after 300 ms answers after it; one kept fails with `timeout` after 1 s and not before 800 ms (contracts/wait-until-port-free.md, "Behaviour"). Done: 3 cases in `core/src/port_forward/kubectl.rs`.
- [x] T014 [US2] In `core/src/port_forward/kubectl.rs`, implement the free-port check as research R7 decides and contracts/wait-until-port-free.md says: connect to `127.0.0.1:<port>` at once and every 200 ms, a refused connection answering, a successful one closed and retried, any other error failing with its message, `timeout` after 1 s. Make T013 pass. Done.
- [x] T015 [P] [US2] Write the stop, channel and life part of `core/tests/port_forward.rs`, with T009's harness: a `DELETE` of a running forward answers `200` `{"status":true}` and the fake's process is gone within 1 s, after which the channel answers for its port and a `POST` on the same local port starts a new call (SC-002); a `DELETE` with no forward answers the same; a `DELETE` sent while a start runs answers the same and the start still answers its port; a fake whose process is killed from the test is forgotten, and the next `POST` makes a new call (FR-009); `waits_in_main_for_the_port_the_renderer_names`, `fails_in_the_renderer_as_main_s_wait_fails` and `refuses_what_is_not_a_port` (research R9's last three rows): `wait-until-port-free` sent from the main window and from the frame answers for a free port, fails with `timeout` for a kept listener, and refuses `0`, `65536`, `1.5` and `null` with a message containing `is not a port` in under 100 ms; `Clusters::disconnect` of the cluster leaves no fake process and frees the local ports within 2 s, as does removing the cluster from the catalog by rewriting the user store without it (SC-005); `stop_all()` leaves no process of `pids()` within 2 s and empties it. These tests fail until T016. Done: 11 cases in `core/tests/port_forward.rs`, with a deleted cluster beside the disconnect and the catalog.
- [x] T016 [US2] In `core/src/port_forward/mod.rs`, implement as research R6 and R7 decide (data-model.md `Slot.pid`, data-model.md `Slot.ended`): `DELETE /api/pods/port-forward/` sending `SIGTERM` with `libc::kill` to the `Running` slot's process only while it is not marked ended, checked under the map's lock, and answering as contracts/routes.md says, the failure with its log line; `end_cluster`, `stop_all` and `pids` as contracts/core-api.md declares; in `new`, a `clusters.on_disconnected` listener holding a weak reference that calls `end_cluster`, as `Terminals::new` in `core/src/terminal/mod.rs` does; `register(&mut channels)` answering `wait-until-port-free` for every view with T014's check and the refusal of contracts/wait-until-port-free.md. In `core/src/lib.rs`, call `port_forwards.register(&mut channels)?` in `build()`, and in the `RunEvent::Exit` handler of `run()` call `port_forwards.stop_all()` before `quitting.disconnect_all()`, with a clone taken before `run` as `terminals` is. Why: FR-011; the Electron build ends no forward at quit, and the event loop drops nothing after it. Make T015 pass. Done. The `DELETE` answers success at once and the reaper sends `SIGTERM`; nothing can fail to signal there, as nothing can in the Electron build, whose `kill()` does not throw, so the `400` of contracts/routes.md is unreachable in both builds (contracts and research R6 updated).
- [x] T017 [US2] Run the cargo gates in `freelens-tauri/src-tauri`. Done.

**Checkpoint**: a stopped forward frees its port, and no kubectl of a forward
outlives its cluster's connection or the application; User Story 2 works.

---

## Phase 5: User Story 3 - See which forwards run (Priority: P3)

**Goal**: `GET` answers which forward runs, and the Port Forwards panel
starts, stops, lists and restores forwards as the Electron build's store
does (FR-007, FR-014 to FR-016).

**Independent Test**: User Story 3's test of spec.md: T018, and quickstart.md
section 5 with the panel.

- [x] T018 [US3] Write the get part of `core/tests/port_forward.rs`, with T009's harness and a kubeconfig of two contexts, so that the catalog has two clusters: a `GET` of a running forward answers `200` `{"port":<its port>}`; of a key never started, of a stopped one, of one whose fake was killed, and of one still starting (mode `silent`, sent during the start) `{"port":null}`; `port=abc` `{"port":null}`; a forward started from the first cluster's host answers `{"port":null}` from the second's, and a `DELETE` from the second's leaves it running. These tests fail until T019. Done: 3 cases.
- [x] T019 [US3] In `core/src/port_forward/mod.rs`, add `GET /api/pods/port-forward/` answering from the `Running` slot only, as contracts/routes.md says. Make T018 pass and run the cargo gates. Done: the route answers from the `Running` slot only; the cargo gates pass.
- [x] T020 [P] [US3] In `core/src/options.rs`, add `Scenario::PortForward`, parsed from `--scenario=port-forward`, with the flag `scenario=port-forward`, and the unit test `scenario_names_port_forward` beside the existing scenario tests, which stay as they are; update the doc comment of `scenario` to name it. Done: and the unit test; the cargo tests of the options pass.
- [x] T021 [US3] Create `ui/port-forwards.ts` with the single-line header, the panel of contracts/panel.md as research R8 decides: the request channels `lens-local-storage:read`, `lens-local-storage:write` and `wait-until-port-free` declared with `getRequestChannel` as `ui/cluster-channels.ts` declares its own; the saved entries in the form of data-model.md "Saved forward" (data-model.md `Saved forward.kind`, data-model.md `Saved forward.namespace`, data-model.md `Saved forward.name`, data-model.md `Saved forward.port`, data-model.md `Saved forward.forwardPort`, data-model.md `Saved forward.protocol`, data-model.md `Saved forward.status`, data-model.md `Saved forward.address`), two entries equal when kind, name, namespace and port are; every write reading the file first and replacing only `port_forwards`; the elements and accessible names of contracts/panel.md "Elements"; start, stop, start again, remove and the status refresh of contracts/panel.md "Behaviour", the routes reached with `fetch` on the page's own origin as `ui/cluster.ts` reaches `/api/stack`; a `restore()` that does what `PortForwardStore.init()` of `pc/renderer/port-forward/port-forward-store/port-forward-store.ts` does and shows the alert; plain elements, no stylesheet, no Node. Done: `PortForwardsPanel` and `runPortForwardScenario`; the routes are reached with `encodeURIComponent` segments, which the core decodes.
- [x] T022 [US3] In `ui/cluster.ts`, create the panel in its own element outside the list area, appended beside the Create panel, shown and hidden with it by `applyState`, and call its `restore()` once, the first time the cluster is ready; under `scenario === "port-forward"`, once the sidebar shows and the restore has ended, run the steps and marks of contracts/panel.md "The scenario" with `markNow`, the waits of 10 s included. Update the comment at the top that lists the scenarios. Done. `ui/catalog.ts` also changed, beyond this task: it opens the kind cluster and passes the scenario to the frame only for the scenarios it lists, which now include `port-forward` (plan.md updated).
- [ ] T023 [US3] Build the pages with `pnpm --filter @freelensapp/freelens-tauri tauri:ui` and run `pnpm biome check freelens-tauri/ui/src/renderer`; then, in the Tauri build started with a data directory that syncs the kind kubeconfig and T003's workload applied, check the first three rows of quickstart.md section 5 by hand. Partly done: the pages build and pass `pnpm biome check` and `pnpm type:check`; the panel's restore, stop and start run in the release bundle under `--scenario=port-forward` (T028). The three rows of quickstart.md section 5 that use the panel's form were not clicked through: the Tauri build's window cannot be driven from this session.

**Checkpoint**: a user of the Tauri build starts, stops and lists forwards in
the panel, and the list survives a restart; User Story 3 works.

---

## Phase 6: User Story 4 - The core answers every channel and route of main-port-forward (Priority: P4)

**Goal**: the lists say the core answers the area, the answers are the
Electron build's, and every case of the existing tests has its core test
(FR-017, FR-018).

**Independent Test**: the cargo tests pass, and the review of T027 finds
each row of research R9's table and of contracts/routes.md covered.

- [x] T024 [P] [US4] Update the section "main-port-forward" of `specs/002-messaging-for-tauri/contracts/channel-list.md`: its introduction says the channel is answered by the core in 012 (`src/port_forward/mod.rs`), for every view, and the routes are those of `specs/004-cluster-frames/contracts/routes.md`, in the form the section "main-kube-tools" uses (FR-017). Done.
- [x] T025 [P] [US4] Add to the route table of `specs/004-cluster-frames/contracts/routes.md` the rows `GET`, `POST` and `DELETE` of `/api/pods/port-forward/`, audience `Clusters`, each saying what it answers by the rules of `specs/012-main-port-forward/contracts/routes.md`, in the form of the `/api/stack` rows (FR-017). Done.
- [x] T026 [US4] Write `specs/012-main-port-forward/measure-port-forward.mjs` with the single-line header, in the style of `specs/010-main-kube-tools/measure-kube-tools.mjs`, with the mode `answers` of research R10, run against the Electron build packaged from the branch (`pnpm build && pnpm build:app:dir`, as quickstart.md's prerequisites say): T003's workload applied with the CoreDNS image filled in and deleted at the end; the Electron build started with a data directory of its own that syncs only the kind kubeconfig and `KUBECONFIG=""`, its cluster frame reached over CDP and the three routes sent with `fetch` from it for the cases of SC-003 (a running forward, a stopped one, one whose pod was deleted, one started again while it runs, a resource that does not exist, a local port in use), the status and body of each written as JSON under `workdir=`. Run it and compare each answer with what T009, T015 and T018 assert; where they differ beyond the local ports kubectl chose and the intended differences of the spec, change the core and its test to the Electron build's answer, and record the case in research R2. Done: with the ignored test `the_answers_on_kind` of `core/tests/port_forward.rs`, which prints the core's answers in the same form. Every case of SC-003 answers the same in both builds but for the ports kubectl chose; `port=abc` differs as the spec intends, recorded in research R2. The case of a local port in use takes both addresses of `localhost`: with a wildcard listener only, kubectl binds the specific addresses and both builds answer `200`.
- [x] T027 [US4] Review SC-006 and SC-007: each row of research R9's table has a passing core test under its name in `core/tests/port_forward.rs`, and each row of contracts/routes.md "The answers" and each case of contracts/wait-until-port-free.md a test; add what is missing and run the cargo gates. Done: each row of research R9's table has its test under its name, and each row of contracts/routes.md and each case of contracts/wait-until-port-free.md a test; a string `port` was added to `refuses_what_is_not_a_port`. The proxy kubeconfig failing before kubectl has no test: a frame's host is always a cluster of the catalog, so it cannot be reached from the routes.

**Checkpoint**: User Story 4 holds.

---

## Phase 7: Polish & Cross-Cutting Concerns

**Purpose**: the comparisons on the kind cluster, the running application,
the Electron build, and the checks of the changed files.

- [x] T028 Add the modes `traffic`, `quit` and `secrets` of research R10 to `specs/012-main-port-forward/measure-port-forward.mjs`: for the Tauri build, the two Electron-form entries written into `lens-local-storage/<clusterId>.json` of the run's data directory before the start, `--scenario=port-forward`, the marks read from its standard output, the local ports read from the file after `pf-restored`, 20 `GET /health` per port and window; for the Electron build the same steps through the routes over CDP; the free port checked within 1 s of each stop and no `kubectl … port-forward` of the run left (SC-001, SC-002, SC-011); `quit` through AppleScript's `quit`, checked every 200 ms for 2 s (SC-005); `secrets` reading the secret with `ps -E` from the forward's kubectl and searching the run's log for it (SC-008). Run each as quickstart.md sections 3 and 4 say, 5 runs for `traffic`, and record the outcome per mode and build in research R10 of `specs/012-main-port-forward/research.md` under "Found while implementing". A failure stops here until its cause is recorded. Done: research R10, "Found while implementing", records the outcome of each mode. `quit` also starts the build again on the same data directory, with the pod's entry Active and the service's Disabled, which checks the restart half of SC-010 without the panel's clicks.
- [ ] T029 Run quickstart.md section 5 by hand in the Tauri build, with the Electron build of `main` as the control, every row including the quit and restart of SC-010, the deleted pod, the empty fields, the disconnect, and the entry without `status`. Record what differs beyond the intended differences of the spec in research R8. For SC-011: in the Electron build of `main`, with a data directory of its own that syncs the kind kubeconfig, start a forward to `pf-measure/pf-echo` from the pod's details and stop a second one, quit, copy the `port_forwards` value of its `lens-local-storage/<clusterId>.json` into the Tauri build's file for the same cluster id, start the Tauri build and open the cluster: the panel shows both entries, starts the Active one, and leaves the Disabled one stopped. The cluster ids of the two builds match only when both sync the same kubeconfig file and context; check that first. Not done: quickstart.md section 5 needs the panel to be clicked in both builds. What runs without clicks is covered: the restart of SC-010 and the restore of SC-011 (T028), the deleted pod and the disconnect (T012, T015), the empty fields (T009).
- [x] T030 [P] Check the headers: `core/src/port_forward/mod.rs`, `core/src/port_forward/kubectl.rs`, `core/tests/port_forward.rs`, `ui/port-forwards.ts`, `core/tests/fixtures/port-forward/pf-echo.yaml` (as a comment) and `specs/012-main-port-forward/measure-port-forward.mjs` carry the single-line header, and no changed file gained the `OpenLens Authors` line. Done.
- [x] T031 [P] Run `pnpm biome check` on the changed TypeScript, script and Markdown files, and `trunk check` on every changed file. Done: `pnpm biome check` and `trunk check` of the changed files pass; `trunk check` found two quoted strings in the fixture, unquoted since.
- [x] T032 Run the Electron build's checks: `pnpm build && pnpm type:check && pnpm test:unit && pnpm test:integration && pnpm knip:check`; compare `pnpm test:unit` with T001; check with `git diff --stat <the commit of T001> -- freelens packages` that no file of the Electron build changed (FR-019, FR-020, SC-009). Done: `pnpm build`, `pnpm type:check`, `pnpm test:unit` (594 test files passed, 7290 tests passed, 29 skipped, as T001), `pnpm test:integration` (4 files passed, 1 skipped) and `pnpm knip:check` pass; `git diff -- freelens packages` is byte for byte the snapshot of T001 (SHA-1 `4d2650105557…`), so no file of the Electron build changed.
- [ ] T033 Run the cargo gates in `freelens-tauri/src-tauri`; compare the test names with T001: every earlier test is still there. Not passing as a whole, for a reason outside this feature: `cargo fmt --check` and clippy pass, and every cargo test passes but `stop_all_leaves_no_shell_running` of `core/tests/terminal.rs`, part of the uncommitted work of spec 005, whose shell outlives `Terminals::stop_all()`: it fails in 8 or 9 of 10 runs, and in 5 of 10 with every line of this feature taken out of `core/src/lib.rs`. 728 tests are listed: all 688 of T001, and 40 new.

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: none; T002 and T003 in parallel.
- **Foundational (Phase 2)**: after Setup; T004 needs T003; blocks every
  story.
- **US1 (Phase 3)**: after Phase 2.
- **US2 (Phase 4)**: after Phase 3, whose slots and reaper it stops.
- **US3 (Phase 5)**: T018 and T019 after Phase 4, whose stop they test; T020
  any time after Phase 2; T021 to T023 after T019.
- **US4 (Phase 6)**: T024 and T025 any time; T026 and T027 after Phases 3 to
  5.
- **Polish (Phase 7)**: after Phases 3 to 6.

### User Story Dependencies

- US1 depends only on the foundational phase. US2 stops what US1 starts.
  US3 gets what US1 starts and US2 stops, and its panel uses all three
  routes and the channel. US4 reviews the others and records the Electron
  build's answers.

### Within Each Story

- Tests before the code they test; `kubectl.rs` before `mod.rs`; the module
  before its registration in `lib.rs`; the cargo gates last.

### Parallel Opportunities

- T002 beside T003.
- T007 beside T009, before T008 and T010.
- T013 beside T015, before T014 and T016.
- T020 beside T018 and T019.
- T024 and T025 beside any phase; T030 and T031 together.

---

## Parallel Example: User Story 1

```text
Task: "T007 [P] [US1] unit tests of one forward's start in core/src/port_forward/kubectl.rs"
Task: "T009 [P] [US1] start part of core/tests/port_forward.rs"
```

## Parallel Example: User Story 2

```text
Task: "T013 [P] [US2] unit tests of the free-port check in core/src/port_forward/kubectl.rs"
Task: "T015 [P] [US2] stop, channel and life part of core/tests/port_forward.rs"
```

---

## Implementation Strategy

### MVP First

1. Phases 1 and 2: the baseline, the fakes, the risk check on kind, the
   parsing.
2. Phase 3: starting a forward.
3. **Stop and validate**: the cargo tests of T009, and T012 on the kind
   cluster.

### Incremental Delivery

1. Starting a forward through the core: the MVP.
2. Stopping it, the free-port wait, and the end of forwards on a disconnect
   and at quit.
3. Getting a forward, and the panel with its saved list.
4. The lists and the Electron build's answers.
5. The comparisons on the kind cluster, the running application and the
   Electron build's checks.
