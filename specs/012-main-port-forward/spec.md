# Feature Specification: Main Port Forward

**Feature Branch**: `spec/tauri-port`

**Created**: 2026-11-29

**Status**: Draft

**Input**: User description: "In the macOS build, port forwards of pods and services start, stop and list as in the Electron build, through the routes of the core. Success: every channel and route of main-port-forward in the list from specs/002-messaging-for-tauri is answered by the new core; the behaviour checked by the existing tests of this area holds; a forward to a pod and to a service on the kind cluster carries traffic, and stopping it frees its local port."

In this specification:

- **The Electron build**, **the Tauri build**, **the core**, **a view** and
  **the data directory** are as in `specs/007-main-foundation/spec.md`. "The
  macOS build" of the input is the Tauri build. **The main window** and **a
  cluster frame** are the views of `specs/004-cluster-frames/spec.md`, and
  **the route table** is that of its `contracts/routes.md`.
- **The catalog** and **the cluster id** are as in
  `specs/008-main-catalog/spec.md`. **Connecting a cluster**, **the kind
  cluster** and **the channel list** are as in
  `specs/009-main-cluster-connection/spec.md`. **The access through the
  application** and **the proxy kubeconfig** are as in
  `specs/010-main-kube-tools/spec.md`.
- **The bundled kubectl** is the kubectl the application ships, pinned in
  `freelens/binaries.lock.json`. The Electron build runs it for every port
  forward, whatever the cluster's version.
- **A port forward** is what the Electron build's main side keeps for one
  port of one pod or service of one cluster: a `kubectl port-forward` that
  the application runs with the bundled kubectl and the access through the
  application, that listens on a local port and carries each connection to
  that port of the resource. **Its key** is the cluster, the kind (`pod` or
  `service`, as the views send it), the namespace, the name and the port of
  the resource. **Its local port** is the port it listens on. **Its address**
  is the local address it listens on: `localhost` unless the view names
  others.
- **Starting a forward** is
  `POST /api/pods/port-forward/{namespace}/{kind}/{name}` of a cluster
  frame's host, with the query `port`, `forwardPort` (the local port the view
  wants, `0` for any) and `address`. **Getting a forward** is `GET` of the
  same path with `port` and `forwardPort`, and **stopping a forward** is
  `DELETE` of it with the same query. These are **the routes of
  main-port-forward**.
- **Waiting for a port to be free** is the channel `wait-until-port-free`: a
  view names a local port, and the answer comes once nothing listens on it.
  It is the only row of the section "main-port-forward" of the channel list,
  and so **the channel of main-port-forward**.
- **The list of port forwards** is what the Electron build's Port Forwarding
  view of a cluster frame shows: the forwards the frame has saved in its
  local storage (`port_forwards`), each with its status, Active or Disabled,
  and its local port, as its store's start and stop set them; the port
  components of a pod's and a service's details get the forward. The renderer
  keeps the list, restarts the saved Active ones when the frame opens, and
  waits for a port to be free after each stop; the main side keeps only the
  forwards that run.
- **The existing tests of this area** are the unit tests, under
  `packages/core/src`, of the areas R9 of
  `specs/001-tauri-shell-spike/research.md` gives main-port-forward (`routes`
  port-forward) and of the channel of main-port-forward:
  `main/routes/port-forward/functionality/port-forward.test.ts` and
  `features/port-forward/wait-until-port-free.test.ts`.

## Clarifications

### Session 2026-11-29

- Q: The renderer's own Port Forwarding view runs only once a later spec runs the renderer in the Tauri build. Which view of the Tauri build offers starting, stopping and the list of port forwards at the end of this feature? → A: A Port Forwards panel of the Tauri build's own cluster frame page, as spec 010 added a Create panel and spec 005 a terminal dock: it starts a forward to a port of a pod or a service, lists the cluster's forwards with their status and local port, and stops, starts again and removes them; it saves the list in the frame's local storage `port_forwards` and starts the saved Active forwards again when the frame opens, as the Electron build's store does (FR-016). The renderer's own view replaces it in the spec that runs the renderer, on the same routes and channel (FR-015).

## User Scenarios & Testing _(mandatory)_

The people served by this feature are the users of the Tauri build, who
forward a port of a pod or a service of a connected cluster to their machine
and reach it there, as in the Electron build; and the maintainers of the
port, for whom port-forward is one of the areas the Tauri build needs before
it can replace the Electron build (Principle VII of the constitution). Users
of the Electron build see no change.

### User Story 1 - Reach a pod or a service through a local port (Priority: P1)

A user with a cluster connected forwards a port of a pod, or of a service, to
a local port, chosen or left to the application, and reaches the resource
through it from a browser or any local client, as in the Electron build.

**Why this priority**: The input names it as the measure of success, and it
is the reason port forwards exist.

**Independent Test**: With the kind cluster connected in each build, and a
pod serving HTTP with a service in front of it, start a forward to the pod
and one to the service from a cluster frame, once with a chosen local port
and once with none, send HTTP requests to each local port, and compare the
answers and the answers of the routes.

**Acceptance Scenarios**:

1. **Given** a connected cluster and a pod that listens on a port, **When**
   its frame starts a forward to that port without a local port, **Then** the
   answer names a local port that was free, and a connection to it reaches
   the pod's port.
2. **Given** a service with a port backed by a running pod, **When** its
   frame starts a forward to that port, **Then** a connection to the local
   port reaches a pod behind the service, as in the Electron build.
3. **Given** a free local port named by the frame, **When** the forward
   starts, **Then** it listens on that port and the answer names it.
4. **Given** a forward of the same key already running, **When** the frame
   starts it again, with any local port or address, **Then** the answer
   names the local port of the running forward and no second forward starts,
   as in the Electron build.
5. **Given** a resource that does not exist, a local port already in use, or
   a cluster the forward cannot reach, **When** the frame starts a forward,
   **Then** the answer is the failure the Electron build gives, no forward of
   that key is kept, and getting it answers that none runs.

---

### User Story 2 - Stop a forward and free its local port (Priority: P2)

A user stops a forward. Its local port is free again at once, so the same
forward, or another one, can start on it, as in the Electron build.

**Why this priority**: The input names it as the second measure of success.
A stop that leaves the port held breaks every later start on that port.

**Independent Test**: Start a forward on a chosen local port in each build,
stop it, wait for the port to be free, start it again at once on the same
port, and check that no process of the first forward is left.

**Acceptance Scenarios**:

1. **Given** a running forward, **When** the frame stops it, **Then** the
   answer is the success the Electron build gives, the forward ends, and
   waiting for its local port to be free succeeds.
2. **Given** a stopped forward, **When** the frame starts it again at once on
   the same local port, **Then** it starts.
3. **Given** no running forward of a key, **When** the frame stops it,
   **Then** the answer is the success the Electron build gives for it.
4. **Given** a local port that something keeps listening on, **When** a view
   waits for it to be free, **Then** the wait fails after the Electron
   build's time limit; **Given** a number that is not a port, **Then** the
   wait is refused at once.

---

### User Story 3 - See which forwards run (Priority: P3)

A user opens the list of port forwards of a cluster and sees which of them
run, on which local port, as in the Electron build, including a forward that
ended by itself because its pod went away.

**Why this priority**: The input names listing beside starting and stopping;
the list is how a user finds a forward again and learns that one has ended.

**Independent Test**: In each build, start forwards to a pod and to a
service, stop one, delete the pod of another, and get each forward from the
frame; compare the answers. Then, in the Tauri build, open the Port Forwards
panel, quit and start the application again, open the cluster, and check
which forwards the panel shows and starts again.

**Acceptance Scenarios**:

1. **Given** a running forward, **When** the frame gets it, **Then** the
   answer names its local port.
2. **Given** a forward that was stopped, or that never started, **When** the
   frame gets it, **Then** the answer says that none runs.
3. **Given** a forward whose kubectl ended by itself (whatever ended it),
   **When** the frame gets it, **Then**
   the answer says that none runs.
4. **Given** the Port Forwards panel of a cluster frame (FR-016), **When**
   the user opens it, **Then** it shows each saved forward of that cluster
   with the status and local port the routes give, and a forward that ended
   by itself shows as Disabled.
5. **Given** saved Active forwards, **When** the user opens the cluster's
   frame again, after closing it or restarting the application, **Then** the
   panel starts them again, and tells the user when one or more could not be
   started, as the Electron build's store does.

---

### User Story 4 - The core answers every channel and route of main-port-forward (Priority: P4)

A maintainer checks the section "main-port-forward" of the channel list and
the route table, and finds each channel and route answered by the core, with
the behaviour the existing tests of this area check.

**Why this priority**: The input makes it a measure of success.

**Independent Test**: Run the tests of the core, and send each route and the
channel from a view of the Tauri build.

**Acceptance Scenarios**:

1. **Given** the Tauri build, **When** a cluster frame sends each route of
   main-port-forward, and a view sends `wait-until-port-free`, **Then** each
   gets the answer of FR-001 to FR-010.
2. **Given** each case of the existing tests of this area, **When** the tests
   of the core run, **Then** a test of the core checks the same behaviour and
   passes.

---

### Edge Cases

- Two requests start the same key at once: one forward starts, and both get
  its local port, or both get its failure. The Electron build can start two
  kubectl processes for the same key in that case; the core does not
  (FR-006).
- The frame names a local port outside 1 to 65535, or one that is not a
  number: the forward takes any free port, as in the Electron build. A
  resource port that is not a number from 1 to 65535 is refused with the
  failure of a start, before kubectl runs.
- The address has spaces, or names several addresses separated by commas:
  the spaces are removed, kubectl listens on each address, and the forward
  counts as started once its local port answers on the first one, as in the
  Electron build. An address such as `0.0.0.0` opens the port to the network,
  as in the Electron build, where the user chooses it in the dialog.
- kubectl does not say which local port it listens on, or the port does not
  answer, within the Electron build's time limit: kubectl is ended and the
  start fails.
- The pod of a forward is deleted, or restarts under another name: what
  happens is kubectl's, as in the Electron build. When kubectl ends, the
  forward is forgotten and getting it answers that none runs; while it runs,
  getting it answers its port, as in the Electron build. A forward to a
  service keeps the pod it picked when it started, as kubectl does.
- The cluster disconnects, is deleted, or leaves the catalog while forwards
  run: the access through the application ends their connections to the
  cluster, and the core ends their kubectl (FR-011).
- The application quits while forwards run: the core ends them (FR-011).
  When the cluster opens again, the panel starts the saved Active ones.
- A saved Active forward names a resource that no longer exists, or a local
  port now in use: the panel's restart fails for it, shows it Disabled, and
  tells the user that one or more could not be started.
- A saved forward is started again while its frame is closed and reopened
  quickly, so that its kubectl still runs: the start answers the running
  forward's local port (FR-001), and no second forward starts.
- A frame names a forward of another cluster: it cannot. Each route acts on
  the forwards of the frame's own cluster only, whatever the request says.
- The main window sends a route of main-port-forward: it is refused, as the
  routes of other areas that need the cluster of the host are refused
  (FR-013).
- Any view, the main window included, waits for a port to be free: it is
  answered, as in the Electron build.
- Values from the request reach kubectl: each value is one argument, never
  read by a shell, and a namespace or a name that kubectl would read as an
  option is refused (FR-012).

## Requirements _(mandatory)_

### Functional Requirements

#### Starting a forward

- **FR-001**: The core MUST answer starting a forward from a cluster frame
  with `{ port }`, the local port the forward listens on: the port of the
  forward of the same key that runs already, whatever local port or address
  the request names, or else that of a new forward of the frame's cluster.
- **FR-002**: A new forward MUST run the bundled kubectl's `port-forward`
  against the frame's cluster through the access through the application,
  with the proxy kubeconfig, its cache directory and the environment the
  core gives tools (`specs/010-main-kube-tools`), and with the arguments of
  the Electron build: the address, the namespace, `<kind>/<name>`, and the
  local port and the resource port.
- **FR-003**: The local port MUST be the one the request names when it is
  from 1 to 65535, and any free port otherwise; the answer MUST name the port
  the forward actually listens on.
- **FR-004**: The address MUST be the request's, with every whitespace
  character removed, and `localhost` when the request has none. A forward MUST count as started
  only once kubectl has said which local port it listens on and that port
  accepts a connection on the first address, each within the Electron
  build's time limit of 15 s, the port checked every 500 ms.
- **FR-005**: When a start fails, the core MUST end the kubectl it started,
  keep no forward of that key, and answer the failure with the status and
  the message of the Electron build: `Failed to forward port <port> to
  <local port>`, or `to random port` when none was named, when kubectl does
  not start forwarding; `Failed to forward port <port>` when the start fails
  before kubectl runs.
- **FR-006**: Requests that start the same key at the same time MUST leave
  at most one forward of that key, and each MUST get its local port or its
  failure.

#### Getting and stopping a forward

- **FR-007**: The core MUST answer getting a forward with `{ port }`, the
  local port of the running forward of the key, or `{ port: null }` when none
  runs.
- **FR-008**: The core MUST answer stopping a forward by ending the kubectl
  of the forward of that key, with `{ status: true }`, as the Electron build
  answers, including when none runs; when it cannot end it, with the status
  and the message `error stopping a forward port <port>` of the Electron
  build.
- **FR-009**: A forward MUST be forgotten as soon as its kubectl ends,
  whatever ended it, so that getting it then answers that none runs and
  starting it starts a new one.
- **FR-010**: The core MUST answer `wait-until-port-free` from every view:
  refuse at once, with an error saying that the value is not a port, a value
  that is not an integer from 1 to 65535; otherwise answer once nothing
  accepts a connection on that local port, checked every 200 ms, and fail
  after 1 s, as in the Electron build.

#### The life of the forwards

- **FR-011**: The core MUST end the forwards of a cluster when that cluster
  disconnects, is deleted or leaves the catalog, and every forward when the
  application quits, so that no kubectl of a forward outlives the
  application or holds a local port it cannot carry traffic on.
- **FR-012**: Each value of a request MUST reach kubectl as one argument,
  never through a shell, and a namespace, kind or name that is empty or
  begins with `-` MUST be refused with the failure of a start before kubectl
  runs. The secret of the access and the environment of kubectl MUST NOT be
  logged; kubectl's error output MAY be logged at the debug level, as the
  Electron build logs it.
- **FR-013**: The routes of main-port-forward MUST answer cluster frames
  only, each for the forwards of its own cluster; the core MUST refuse them
  from the main window as it refuses the other routes that need the cluster
  of the host (the route table).

#### The view

- **FR-014**: The list of port forwards MUST stay in the view (FR-016), as in
  the Electron build: the core keeps only the running forwards, and starts
  none by itself.
- **FR-015**: The renderer of the Electron build MUST reach the routes and
  the channel of the core unchanged, with the same paths, queries and
  answers, so that its Port Forwarding view and dialog run on the Tauri build
  without a change once the renderer runs there.
- **FR-016**: The Tauri build's own cluster frame page MUST offer a Port
  Forwards panel (Clarifications) that, through the routes and the channel
  of main-port-forward only, as the Electron build's store does:
  - starts a forward to a port of a pod or a service of the frame's cluster,
    named by kind, namespace, name and port, with a local port the user may
    choose, and shows the answer, the local port or the failure;
  - lists the cluster's forwards, each with its kind, namespace, name, port,
    local port and status, Active or Disabled, the status read by getting
    the forward;
  - stops a forward and then waits for its local port to be free, starts a
    stopped one again, and removes one, stopping it first;
  - saves the list in the frame's local storage under `port_forwards`, in
    the form the Electron build's store saves it, and when the frame opens,
    starts the saved forwards whose status is Active or missing, and tells
    the user when one or more could not be started.

#### The channels, the routes and the tests

- **FR-017**: Each route and the channel of main-port-forward MUST be
  answered by the core; its row in the channel list, and a row of each route
  in the route table, MUST say so.
- **FR-018**: The behaviour that the existing tests of this area check MUST
  hold in the core: each of their cases MUST have a test of the core that
  checks the same behaviour.

#### The Electron build

- **FR-019**: The Electron build MUST keep its behaviour, its files, its
  routes and its channels, and its extension API MUST NOT change (Principle
  III of the constitution).
- **FR-020**: The Electron build MUST keep building, and MUST pass its unit
  and integration tests (Principle VII). An existing test MUST NOT be
  removed or weakened to make it pass.

### Key Entities

- **Port forward**: its key (cluster, kind, namespace, name, resource port),
  its local port, its address, and the kubectl that carries it; exists from
  the moment it listens until its kubectl ends.
- **Start request**: the key, less the cluster, which is the frame's own; the
  local port wanted, possibly none; the address, possibly none.
- **Start answer**: the local port, or a failure with its message.
- **Get answer**: the local port of the running forward, or none.
- **Stop answer**: success, or a failure with its message.
- **The list of port forwards**: the view's saved forwards of a cluster,
  each with its kind, namespace, name, port, local port, status and
  address, in the frame's local storage under `port_forwards`; not kept by
  the core.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: On the kind cluster, a forward to a pod's HTTP port and one to
  a service's port, each started from a cluster frame of the Tauri build once
  with a chosen local port and once with none, answer 20 of 20 HTTP requests
  sent to the local port with the pod's answer, as the Electron build does
  for the same steps.
- **SC-002**: After each of those forwards is stopped, waiting for its local
  port to be free succeeds within 1 s, no kubectl of the forward is left
  running, and starting it again at once on the same local port succeeds, in
  each of 5 runs.
- **SC-003**: For a running forward, a stopped one, one whose pod was
  deleted, one started again while it runs, a resource that does not exist
  and a local port in use, the answers of the three routes equal those of the
  Electron build for the same steps, field by field, local ports that kubectl
  chose aside.
- **SC-004**: Ten requests that start the same key at the same time leave one
  kubectl running, and all ten answers name its local port.
- **SC-005**: Within 2 s of the cluster disconnecting, and within 2 s of the
  application quitting, no kubectl of a forward it started is left running,
  and the local ports of its forwards are free.
- **SC-006**: A review of the section "main-port-forward" of the channel list
  and of the route table finds, for the channel and for each route, the core
  named as its answerer and a test of the core that shows its answer.
- **SC-007**: Each case of the existing tests of this area has a test of the
  core that checks the same behaviour, and the tests of the core pass.
- **SC-008**: After starting, getting and stopping forwards, the secret of
  the access appears in no line of the log, and no line of the area lists
  kubectl's environment or its output.
- **SC-009**: The Electron build builds, and its unit and integration tests
  pass, with no existing test removed or weakened.
- **SC-010**: On the kind cluster, with the Port Forwards panel only, a user
  starts a forward to the pod and one to the service, sees both Active with
  their local ports, stops one and sees it Disabled, quits and starts the
  application again, opens the cluster, and finds the Active one started
  again and carrying traffic, and the Disabled one still stopped.
- **SC-011**: A `port_forwards` entry the Electron build saved for a cluster,
  copied into the Tauri build's local storage for the same cluster, is shown
  by the panel and started again when its status is Active.

## Assumptions

- The behaviour to match is that of the Electron build's main side:
  `main/routes/port-forward` (the three routes and `PortForward`),
  `features/port-forward/main` (the channel), and the reading of kubectl's
  output by `main/utils/get-port-from-stream.injectable.ts`, with its time
  limit of 15 s. The time limits of FR-004 and FR-010 are the Electron
  build's; the input sets no time, so none is measured beyond them.
- The Electron build runs the bundled kubectl for every port forward (R8 of
  `specs/001-tauri-shell-spike/research.md`); the core does the same, and
  the version-matched kubectl of spec 010 is not used here.
- kubectl's port-forward reaches the cluster through the access through the
  application as an upgrade, which the access passes through since spec 005
  (its research R11). This feature depends on it and adds no other path to
  the cluster.
- The Electron build's main side has no code that ends forwards when a
  cluster disconnects or the application quits: its forwards end when their
  kubectl ends by itself. The core ends them (FR-011), so that a forward
  never keeps a local port it cannot carry traffic on; the view sees the
  same answer as when kubectl ends by itself, and restarts the saved Active
  forwards when the frame opens again, as in the Electron build.
- The intended differences from the Electron build are where it has a race
  or leaves a kubectl running (FR-006, FR-011), and, for requests no view of
  either build sends, where the core refuses earlier or more plainly: the
  main window's requests (FR-013), an empty segment and a non-integer local
  port (FR-003, FR-012), and a kubectl that ends before it reports or
  before its port answers, which fails at once rather than at the time
  limit; and `wait-until-port-free`
  names a `NaN` as `null`, which is what the view's JSON sends. Every other
  answer is the Electron build's.
- The forwards are kept in memory by the core and are not saved; the list a
  user sees after a restart is the view's saved list (FR-014).
- The Port Forwards panel is the Tauri build's own, like the Create panel of
  spec 010 and the terminal dock of spec 005, and is replaced by the
  renderer's Port Forwarding view and dialog in the spec that runs the
  renderer in the Tauri build. It offers what the Electron build's store
  does; what the Electron build's view adds on top of it, such as opening a
  forward in the browser, its protocol, its search and its details panel,
  comes with the renderer's view.
- Tests and measurements use the kind cluster only, never the user's own
  clusters or kubeconfig files, with a pod serving HTTP and a service in
  front of it made for them and removed afterwards, and local ports chosen
  free on the machine.
- Depends on the channels of `specs/002-messaging-for-tauri`, the views and
  the route table of `specs/004-cluster-frames`, the local storage of
  `specs/007-main-foundation`, the cluster connection of
  `specs/009-main-cluster-connection`, the access through the application
  and the bundled kubectl of `specs/010-main-kube-tools`, and the upgrades
  of `specs/005-terminal-pty`.
