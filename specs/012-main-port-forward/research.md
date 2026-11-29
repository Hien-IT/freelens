# Research: Main Port Forward

Phase 0 of [plan.md](./plan.md). Each item states the decision, why, and what
was set aside. **Verified** marks a fact read in the code of this repository
during planning; anything else is a decision of this plan.

## R1. Where the forwards live

**Decision**: A new module `src/port_forward/` of the core, with two files:

- `mod.rs`: `PortForwards`, the shared handle that keeps the running
  forwards, answers the three routes and `wait-until-port-free`, and ends
  forwards on a disconnect and at quit;
- `kubectl.rs`: one forward's process: starting kubectl, reading the local
  port it reports, waiting until that port answers, and the check that a
  local port is free.

`build()` of `src/lib.rs` creates `PortForwards` after `KubeTools`, from
`Clusters`, `KubeTools` and the log, registers its channel there, and keeps
it in `Core`; `run()` adds its routes beside those of
`kube_tools::register_routes`, and calls `PortForwards::stop_all()` in the
`RunEvent::Exit` handler before `disconnect_all()`.

- The Electron build keeps its forwards in a static list of `PortForward`,
  found by cluster, kind, name, namespace and port; `forwardPort` and
  `address` play no part in the lookup (**Verified**,
  `main/routes/port-forward/functionality/port-forward.ts`).
- `KubeTools` gives the proxy kubeconfig, the secret through
  `environment`/`env::with_access`, and the bundled kubectl's path through its
  `Preparer` (**Verified**, `src/kube_tools/mod.rs`, `src/kube_tools/env.rs`,
  `Preparer::bundled_path`). A one-line accessor,
  `KubeTools::bundled_kubectl()`, exposes that path; no other change of
  `kube_tools` is needed.
- `Clusters::on_disconnected` calls its listeners with the id of every
  cluster that disconnects, a cluster that leaves the catalog and a deleted
  one included, after its watches end (**Verified**, `src/cluster/mod.rs`
  `left_the_catalog`, `delete`, and the terminals' use of it in
  `src/terminal/mod.rs`).

**Rationale**: R9 of spec 001 makes port-forward an area of its own that
depends on kube-tools, and the terminals of spec 005 set the pattern of an
area with its own handle, its own disconnect listener and its own stop at
quit. Two files keep the process handling, which the tests drive with a fake
kubectl, apart from the routing and the registry.

**Alternatives considered**: Adding the forwards to `kube_tools` (it would
hold processes with a life of their own beside the one-shot applier runs);
one file (the process handling and the registry each carry their own tests,
and together pass 500 lines).

## R2. The requests and their answers

**Decision**: One prefix route per method, `GET`, `POST` and `DELETE` on
`/api/pods/port-forward/`, `Audience::Clusters`, each taking the cluster from
the `View::Cluster` the host names.

- The rest of the path MUST be exactly three segments,
  `{namespace}/{kind}/{name}`, each percent-decoded as UTF-8, as `@hapi/call`
  decodes the Electron router's parameters (**Verified**, `lib/index.js`,
  `Decode.decode`); a segment whose escapes are not valid UTF-8 gets `404`,
  where `@hapi/call` gives an error that the router treats as no match
  (**Verified**, `main/router/router.ts`); another number of segments gets
  `404`, empty, as a path the Electron router does not match. An empty
  segment is refused as FR-012 says rather than with the Electron router's
  `404`, so that the panel shows a start's failure for an empty field.
- The query is read as the Electron route reads it with `Number(...)`:
  - `port` and `forwardPort` are parsed as JavaScript's `Number` parses a
    string (spaces trimmed, the empty text and a missing value are `0`,
    decimal, `0x`/`0o`/`0b` and exponent forms, anything else `NaN`), and
    written back as JavaScript prints a number in the messages;
  - the local port asked for is `forwardPort` when it is an integer from 1 to
    65535, else `0` (FR-003); the Electron build also passes a fractional
    one to kubectl, which then fails; the core asks for any free port
    instead, the one difference of this kind, which no view of either build
    sends;
  - `address` as given, every whitespace character removed, `localhost` when
    the query has none (FR-004).
- A start whose `port` is not an integer from 1 to 65535, or whose namespace,
  kind or name is empty or begins with `-`, is refused before kubectl runs with the
  answer of a failure before kubectl (FR-005, FR-012). A get or a stop with
  such a `port` finds no forward.
- Answers, as the Electron router writes them (**Verified**,
  `main/router/router-content-types.ts`, `route.ts`): success `200`
  `application/json` with `{"port":N}`, `{"port":null}` or `{"status":true}`;
  a route's failure `400` `application/json` with `{"message":"…"}`. Every
  answer carries `Cache-Control: no-store`, as the core's other routes do
  (`respond` of `src/kube_tools/mod.rs`, **Verified**).
- From the main window the routes look absent, `404`, as every route of the
  other kind of view does in the core (**Verified**, `Routes::handle`). The
  Electron build answers `400` `Cluster missing` there; no view of either
  build sends it.

**Rationale**: The renderer that replaces the panel later sends exactly what
the Electron build's store sends (FR-015), so the core reads it the same way
and answers the same bytes. `measure-port-forward.mjs answers` records the
Electron build's answers for the cases of SC-003, and the tests assert them.

**Found while implementing**: on the kind cluster, the Electron build
answers `port=abc` with `400` `Failed to forward port NaN to random port`,
because it runs kubectl with `0:NaN`, which fails; the core refuses the value
before kubectl runs, with `Failed to forward port NaN`, as FR-005 and FR-012
say. It is one of the plainer refusals the spec's Assumptions name; no view
sends such a port.

**Alternatives considered**: Parsing the ports as plain integers only (a
query such as `port=0x50` or `port=` would then fail where the Electron build
forwards port 80 or refuses with a different message); taking the segments
undecoded (Kubernetes names need no escape, but the Electron build decodes
them, and the renderer's `urlBuilderFor` may encode them).

## R3. Running kubectl

**Decision**: A new forward runs the bundled kubectl, as the Electron build
does for every port forward (**Verified**, `create-port-forward.injectable.ts`
`getBundledPath`, and R8 of `specs/001-tauri-shell-spike/research.md`):

- the arguments of the Electron build, in its order: `--kubeconfig <proxy
  kubeconfig> --cache-dir <cache> port-forward --address <address> -n
  <namespace> <kind>/<name> <local or empty>:<port>`, where the local part is
  the local port asked for, `0` included, as `${forwardPort ?? ""}` writes
  it (**Verified**, `port-forward.ts`);
- the environment `env::with_access` builds from the shell sync's
  environment, which adds `KUBECACHEDIR` and the secret, as the applier's
  runs get it (`run_parts`, **Verified**), and as the Electron build builds
  `withFreelensProxyCredentialEnv({ ...process.env, KUBECACHEDIR })`;
- no shell between the core and kubectl: each value is one argument;
- standard input closed; standard output and standard error piped and read
  until kubectl ends. Standard output must be read for the forward's whole
  life, because kubectl writes `Handling connection for <port>` for each
  connection, and a pipe nobody reads fills and stops kubectl. Standard
  error is read and dropped: the Electron build logs it at the debug level,
  which the core's log does not have outside the catalog (**Verified**,
  `src/messaging/mod.rs` `Log`), and FR-012 allows leaving it out.

**Rationale**: The same kubectl, arguments and environment give the same
behaviour and the same reach through the access of spec 010, which passes
kubectl's upgrade through since spec 005 (its research R11, **Verified**,
`src/kube_tools/access.rs` `upgrade`).

**Alternatives considered**: The version-matched kubectl of spec 010 (the
Electron build does not use it here, and a download would delay the first
forward); a port-forward client in the core with kube-rs's `Portforwarder`
(adds the `ws` feature to the core, and drops the parity with kubectl's own
behaviour that the Electron build gives, address handling included).

## R4. When a forward counts as started

**Decision**: As `PortForward.start()`:

1. Read standard output line by line until a line matches
   `^forwarding from (?<address>.+) ->`, case-insensitive, as
   `getPortFromStream` matches each chunk (**Verified**). The port is the
   part after the last `:` of the address, which covers `127.0.0.1:8080` and
   `[::1]:8080`. The limit is 15 s, `getPortFromStream`'s default
   (**Verified**).
2. Then connect to that port on the first address of the request, every
   500 ms, until a connection succeeds, for at most 15 s, as
   `waitUntilUsedOnHost` does (**Verified**); a refused connection is
   retried, any other error fails the start, as `tcp-port-used` rejects on
   any error other than `ECONNREFUSED` (**Verified**).
3. Only then is the forward listed, with the reported port as its local
   port.

When kubectl ends, its standard output closes before a line matched: the
start fails at once. The Electron build waits for its 15 s limit in that
case, because `getPortFromStream` does not listen for the end of the stream
(**Verified**); the answer is the same, earlier.

Any failure ends kubectl (`SIGKILL`, since it never started forwarding) and
answers `Failed to forward port <port> to <local port>`, or `… to random
port` when no local port was asked for; a failure before kubectl runs (no
proxy kubeconfig, a refused value) answers `Failed to forward port <port>`
(FR-005, **Verified**, `start-port-forward-route.injectable.ts`). The start
is logged with the Electron build's lines, `Creating a new port-forward
<namespace>/<kind>/<name>:<port>` and `[PORT-FORWARD-ROUTE]: failed to start
a port-forward`, with the namespace, port, kind and name only.

The three limits live in a `Timing` value, 15 s, 500 ms and 15 s by default,
which the tests shorten, as `Limits` does for the access of spec 010.

**Rationale**: The same two checks decide in both builds when the user gets a
port, so a forward is never answered before it accepts a connection.

**Alternatives considered**: Answering as soon as kubectl reports the port
(a connection could then be refused for a moment, which the Electron build
avoids); reading kubectl's `--address` from the report rather than the
request (the Electron build connects to the requested one).

**Found while implementing**:

- A kubectl that reports its port and then ends fails the start at once
  too: the wait for the port races the end of the process. The Electron
  build waits for its 15 s limit there; the answer is the same.
- After its pod is deleted, kubectl 1.37.2 keeps running, and its port keeps
  listening: on the kind cluster it was still running 60 s after the
  deletion, and ended at the next connection, with `lost connection to
  pod`. Until then a get answers its port, as in the Electron build, which
  runs the same kubectl (spec.md, edge cases).
- kubectl 1.37.2 negotiates the WebSocket tunnel,
  `SPDY/3.1+portforward.k8s.io`, through the access of spec 010
  (T004, `-v=8`), and the forward carries traffic through it.

## R5. One forward per key

**Decision**: `PortForwards` keeps a map from the key to a slot behind one
`std::sync::Mutex`:

- `Starting`: a `futures::future::Shared` of the start, which every request
  for the same key joins; its outcome, the local port or the failure, is
  every joined request's answer (FR-006, SC-004);
- `Running`: the forward, with its local port, its process id and whether it
  has ended.

A start of a key that is `Running` answers its local port at once, whatever
local port or address it names (FR-001). A start whose shared future fails
removes the slot. A get or a stop finds only `Running` slots: a get of a key
that is starting answers `{ "port": null }`, and a stop of it answers
`{ "status": true }` and leaves the start running, as the Electron build
does, which lists a forward only once it has started (**Verified**). A start
outlives the request that began it: dropping one request does not cancel the
shared start.

**Rationale**: The Electron build's check and its push are separated by the
start, so two concurrent requests can start two kubectl processes for one
key; joining the first start removes that race with no change of answer for
a single request.

**Alternatives considered**: A lock per key held during the start (a second
request would start a new kubectl after a failure of the first, so the two
requests would not share an outcome, which the edge case of the spec asks
for).

## R6. Stopping, ending by itself, disconnect and quit

**Decision**:

- A task per forward waits for kubectl to end; when it ends, for whatever
  reason, the task marks the forward ended and removes its slot if the slot
  still holds that forward (FR-009), as `Terminals::forget` does
  (**Verified**). The process is reaped there, so no zombie is left.
- A stop wakes the reaper of the `Running` slot of its key, which sends
  `SIGTERM`, as `ChildProcess.kill()` does (**Verified**), to a process it
  has not reaped yet, so a process id is never signalled after it was
  reaped. The answer is `{ "status": true }`, at once, as in the Electron
  build; the view then waits for the port to be free (R7). Nothing can fail
  there: the Electron build's answer `error stopping a forward port <port>`
  is unreachable too, since `kill()` does not throw (**Verified**,
  `port-forward.ts` `stop`), so FR-008's failure answer is given by neither
  build.
- `Clusters::on_disconnected` stops every forward of that cluster, and
  drops the starts under way for it, whose kubectl is killed once it has
  started (FR-011).
- `PortForwards::stop_all()`, called from the synchronous `RunEvent::Exit`
  handler, sends `SIGTERM` by process id to every running forward that its
  reaper has not marked ended, and clears the map;
  kubectl ends with its parent's last signal, so no task of the async runtime
  has to run after the exit event (FR-011, SC-005).

**Rationale**: `SIGTERM` is what the Electron build sends, and kubectl ends
on it; the reaper alone owns the child, so a stop only wakes it, and
`stop_all`, which runs when no task will, needs only the process id and the
ended mark. The Electron build ends no forward on a disconnect or at
quit (**Verified**: no code outside the three routes refers to
`PortForward`); the core does, as the spec decides (Assumptions).

**Alternatives considered**: Waiting in the stop for kubectl to end before
answering (the Electron build answers at once, and the view's wait for the
port is the step that makes the stop safe to follow); `kill_on_drop`
(nothing drops the children at exit, since the event loop ends the process
without dropping `run`'s locals, **Verified**, comment in `src/lib.rs`).

## R7. Waiting for a port to be free

**Decision**: The core answers `wait-until-port-free` for every view:

- the request is `{ "port": … }`; anything but an integer from 1 to 65535
  is refused at once with the error `"<value>" is not a port`, the value
  written as the JSON it arrived as. `NaN`, which the view's JSON turns into
  `null`, arrives as `null`, so the message reads `"null" is not a port`; the
  existing test checks only `is not a port` (**Verified**,
  `wait-until-port-free.test.ts`);
- otherwise the core connects to `127.0.0.1:<port>` at once and then every
  200 ms: a refused connection answers with no value; a connection that
  succeeds is closed and retried; any other error fails with its message;
  after 1 s the request fails with `timeout`, as
  `waitUntilFree(port, 200, 1000)` of `tcp-port-used` does (**Verified**).

**Rationale**: The same checks, the same host and the same limit as the
Electron build's main side, which the renderer already waits on.

**Alternatives considered**: Binding the port to test it (it would answer
differently from a connect when another address holds the port, and briefly
holds the port the view is about to use).

## R8. The Port Forwards panel

**Decision**: A new file of the Tauri build's pages,
`freelens-tauri/ui/src/renderer/port-forwards.ts`, used by `cluster.ts` as
the Create panel is, in its own element outside the lists that each cluster
state replaces, shown while the cluster is ready:

- **Storage**: the list is the `port_forwards` key of the frame's local
  storage, read with `lens-local-storage:read { clusterId }` and written with
  `lens-local-storage:write { clusterId, state }`, the channels the core
  answers since spec 007 (**Verified**, channel list), which keep
  `<data directory>/lens-local-storage/<clusterId>.json`, the file the
  Electron build's renderer keeps the same key in (**Verified**,
  `renderer/utils/create-storage/initialize-state.injectable.ts`,
  `port-forward-store.injectable.ts`). Each write reads the file first and
  replaces only `port_forwards`, so the other keys of the file stay. Each
  entry has the form of `ForwardedPort` (**Verified**,
  `port-forward-item.ts`).
- **Restore**: once per page, when the cluster is first ready, the saved
  entries are added as `PortForwardStore.init()` adds them: the Disabled ones
  as they are, then the ones whose status is Active or missing started
  together; when one of those is refused or comes back Disabled, the panel
  shows `One or more port-forwards could not be started` in an element of
  role `alert` (**Verified**, `port-forward-store.ts`).
- **Actions**: start (kind `pod` or `service`, namespace, name, port, local
  port, which may be empty), stop (`DELETE`, then `wait-until-port-free` of
  the local port, then Disabled), start again (with the last local port,
  as the store's `start` does), remove (stop first, ignoring a failure of a
  Disabled one, then drop the entry) (**Verified**, `port-forward-store.ts`).
  The address is not offered: every entry the panel adds has `localhost`;
  an entry with another address, saved by the Electron build, keeps it.
- **Status**: each time the panel renders, it gets every entry and shows
  Active with the answered local port, or Disabled, so a forward that ended
  by itself shows Disabled (User Story 3). The Electron build's list shows
  the store's own status, set by its start and stop, and its pod and service
  port components get the forward (**Verified**, `pod-container-port.tsx`,
  `service-port-component.tsx`); the panel combines both, as the spec states.
- **Markup**: plain elements with accessible names and no stylesheet, as the
  Create panel (**Verified**, `cluster.ts`).

**Rationale**: The same key, file and entry form make SC-011 hold and let the
renderer's own view take the list over unchanged (FR-015). Doing exactly what
the store does keeps the panel small: everything else of the Electron view
(the dialog's address, protocol, opening in the browser, the details panel,
search) comes with the renderer (spec Assumptions).

**Alternatives considered**: The page's `localStorage`, as the terminal dock
keeps its tabs (the Electron build's saved list would not be found, and the
renderer would not find the panel's); a periodic refresh of the status
(neither the Electron list nor the spec asks for it).

## R9. Testing the core

**Decision**: Unit tests in `src/port_forward/*.rs` for the parsing
(`Number`, the path, the report line, the address split) and the free-port
check against real sockets; integration tests in `tests/port_forward.rs`
through the routes and channels of a core built with `register_core`, with a
fake cluster from `tests/fake_api` and a fake kubectl:

- The fake kubectl is a shell script written by the test into the bundled
  directory of the core, as `tests/terminal.rs` does (**Verified**): it
  records its arguments and `KUBECACHEDIR` through `fake_kubectl_script`'s
  recorder (**Verified**, `tests/fake_api/mod.rs`), then, by a mode file the
  test writes, either prints `Forwarding from 127.0.0.1:<p> -> <port>` and
  execs `/usr/bin/nc -lk 127.0.0.1 <p>`, where `<p>` is the local port asked
  for or a free port the test picked; or prints nothing and sleeps; or prints
  the line and exits; or writes an error and exits with 1. macOS ships `nc`
  with `-l` and `-k` (**Verified**, `/usr/bin/nc`).
- The tests shorten `Timing` to keep the failure cases under a second.
- The bundled kubectl against the fake API is not used here: the fake API
  answers an upgrade with an echo (**Verified**, `Answer::Upgrade`), not the
  SPDY or WebSocket protocol of port-forward. The real kubectl is exercised on
  the kind cluster (R10).

Each case of the existing tests of this area gets a core test (FR-018,
SC-007):

| Existing case                                                                                | Core test                                                                                                                              |
| -------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `PortForward` runs kubectl with the proxy kubeconfig and its cache directory                 | a start runs the bundled kubectl with the Electron build's arguments, `KUBECACHEDIR` and the secret, and answers the reported port     |
| `PortForward` kills kubectl and lists nothing when kubectl never says which port it forwards | a start whose kubectl reports no port fails with the Electron message, kubectl's process is gone, and a get answers `{ "port": null }` |
| wait-until-port-free waits in main for the port the renderer names                           | the channel answers for a port nothing listens on, and for one whose listener closes within the limit                                  |
| wait-until-port-free fails in the renderer as main's wait fails                              | the channel fails with `timeout` for a port that keeps listening                                                                       |
| wait-until-port-free refuses 0, 65536, 1.5 and NaN, which are not ports                      | the channel refuses `0`, `65536`, `1.5` and `null` with `is not a port`, at once                                                       |

Beyond them, tests cover FR-001 to FR-013: the running forward answered
again, a chosen and an unchosen local port, the address default and its
spaces, the failure messages, ten concurrent starts with one kubectl, a get
and a stop with and without a forward, the forward forgotten when kubectl
ends, the forwards of a cluster ended on its disconnect and when it leaves
the catalog, `stop_all`, the main window's `404`, a frame reaching only its
own cluster's forwards, the refused values, and no secret in the log.

**Rationale**: The fake kubectl makes every branch of the start reachable and
fast; the same recorder as spec 010's keeps the argument checks comparable.

**Alternatives considered**: A Rust helper binary as the fake (needs a build
step of its own for the tests); Python's `http.server` (not on every Mac).

## R10. Checking against the Electron build on the kind cluster

**Decision**: `specs/012-main-port-forward/measure-port-forward.mjs`, written
in implementation, in the style of `measure-kube-tools.mjs` of spec 010
(**Verified**), with these modes, each on the kind cluster only and with
`--kubeconfig` given to every kubectl it runs:

- **The workload**: the script creates, in a namespace `pf-measure`, a
  ConfigMap with a Corefile that serves CoreDNS's `health` plugin on 8080, a
  pod `pf-echo` from the CoreDNS image the kind node already holds, with
  `imagePullPolicy: IfNotPresent`, and a service `pf-echo` whose port 80
  targets 8080; `GET /health` answers `OK`. The namespace is deleted at the
  end. No image is pulled, so the check runs without network.
- `answers`: the Electron build's answers to the cases of SC-003, sent from
  its cluster frame through CDP, as spec 010's `answers` mode sends
  `/api/stack`, written as JSON that the core's tests compare with.
- `traffic` (SC-001, SC-002, SC-011): for the Electron build, the routes sent
  from its frame through CDP; for the Tauri build, the script writes two
  Electron-form entries (the pod without a local port, the service with a
  free one it picked) into the cluster's `lens-local-storage` file of the run's
  data directory and starts the build with `--scenario=port-forward`; the
  frame restores them and marks `pf-restored`; the script reads the local
  ports from the file and sends 20 HTTP requests to each; the page then
  stops each forward, waits for its port and marks the time, starts it again
  on the same port and marks `pf-restarted`, and the script sends 20 more.
  The page waits 10 s after each mark for the script's requests.
- `quit` (SC-005): after `pf-restored`, the script quits the Tauri build with
  AppleScript's `quit`, which reaches `RunEvent::Exit`, and checks every
  200 ms for 2 s that no `kubectl … port-forward` of the run is left and that
  both local ports refuse connections.
- `secrets` (SC-008): while a forward runs, the script reads the secret from
  the environment of the kubectl process (`ps -E`), and after the stop
  searches the run's log for it.

The concurrency of SC-004 and the disconnect of SC-005 are checked by the
core's tests (R9) and repeated by hand in the quickstart; SC-010 is a
quickstart step, since it is a user's walk through the panel.

**Rationale**: The Tauri pages cannot be driven over CDP, so they run a
scenario and mark, as in specs 009 to 011; seeding the panel's saved list
both feeds the scenario and proves the restore of the Electron form.

**Found while implementing** (2026-11-29, kind v1.37.0, the Electron build
packaged from the branch, the Tauri build's release bundle):

- `answers`: every case of SC-003 answers the same in both builds, but for
  the local ports kubectl chose; `port=abc` differs as R2 records. The case
  of a local port in use takes `127.0.0.1` and `::1`: with a wildcard
  listener only, kubectl binds the specific addresses and both builds answer
  `200`.
- `traffic`, 5 runs per build: 20 of 20 `GET /health` answer `OK` on the
  pod's and the service's local ports, before and after the restart, in
  every run; the restart takes the same local ports; no kubectl of a stopped
  forward is left 1 s after the stops. After a stop the port refuses
  connections 21 to 23 ms after the Electron build's `DELETE` answer, and
  0 to 1 ms after the Tauri panel's stop, which has already waited for the
  port. The Tauri build restores both Electron-form entries Active (SC-011).
  A first series counted the forwards the Tauri scenario had already started
  again as left; the script checks the process ids of the stopped forwards
  now.
- `quit`: 129 and 132 ms after AppleScript's `quit`, no kubectl of a forward
  is left and the port refuses connections (SC-005). Started again, the
  Active pod forward runs again and answers 20 of 20, and the Disabled
  service forward stays stopped (SC-010, without the clicks of the panel).
- `secrets`: the secret read from the forward's kubectl is in no file of
  the run's log or data directory (SC-008).

**Alternatives considered**: An `nginx` or `agnhost` image (needs a pull);
the CoreDNS pods of `kube-system` (would make the check depend on the
cluster's own DNS and read from a system namespace, where the spec asks for
a workload made for the check).

## R11. Dependencies

**Decision**: None added. `tokio` (`process`, `net`, `time`, `io-util`),
`futures` (`Shared`), `libc` (`kill`), `http` and `serde_json` are in the
crate already (**Verified**, `Cargo.toml`). The panel uses the messaging
packages the pages already use.

**Rationale**: Everything the area needs is there; `Cargo.lock` does not
change.

**Alternatives considered**: `tcp-port-used`-like crates (a connect loop is
a few lines on `tokio::net::TcpStream`).
