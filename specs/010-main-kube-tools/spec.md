# Feature Specification: Main Kube Tools

**Feature Branch**: `spec/tauri-port`

**Created**: 2026-11-27

**Status**: Draft

**Input**: User description: "In the macOS build, applying, patching and deleting resources from the cluster views, and getting a kubectl that matches the cluster's version, work as in the Electron build. Success: every channel of main-kube-tools in the list from specs/002-messaging-for-tauri is answered by the new core; the behaviour checked by the existing tests of this area holds; a kubectl downloaded for a cluster's version is used only when its digest matches packages/kubectl-versions/build/checksums.json, as in the Electron build; on the kind cluster of specs/baseline.md, the time from applying a resource to the object existing is no longer than in the Electron build."

In this specification:

- **The Electron build**, **the Tauri build**, **the core**, **a view** and
  **the data directory** are as in `specs/007-main-foundation/spec.md`. "The
  macOS build" of the input is the Tauri build. **The main window** and **a
  cluster frame** are the views of `specs/004-cluster-frames/spec.md`.
- **The catalog**, **the cluster id** and **a cluster store entry** are as in
  `specs/008-main-catalog/spec.md`. **Connecting a cluster**, **the cluster
  state**, **the /api-kube proxy**, **the shell sync**, **the kind cluster**
  and **the channel list** are as in
  `specs/009-main-cluster-connection/spec.md`.
- **Applying a resource** is what the Electron build does for the Create
  Resource dock of a cluster frame: the frame sends a manifest to
  `POST /api/stack` of its host; main removes the object's `status`, its
  `resourceVersion` and its `kubectl.kubernetes.io/last-applied-configuration`
  annotation, runs `kubectl apply` with the result against the frame's
  cluster, and answers kubectl's output or its error.
- **Patching through kubectl** is what the Electron build does for
  `PATCH /api/stack` of a cluster frame's host: it runs `kubectl patch` with a
  JSON patch for the named resource, and answers kubectl's output, or fails
  with its error.
- **Applying all** and **deleting all** are the channels `kubectl-apply-all`
  and `kubectl-delete-all`: `kubectl apply` or `kubectl delete` of a list of
  manifests against the named cluster, with the extra arguments the view
  gives, answered as `Result<string, string>`.
- **The routes of main-kube-tools** are `POST /api/stack` and
  `PATCH /api/stack` of a cluster frame's host. **The channels of
  main-kube-tools** are the rows of the section "main-kube-tools" of the
  channel list: `kubectl-apply-all` and `kubectl-delete-all`.
- **The access through the application** is what the Electron build gives
  every tool it runs against a connected cluster: a kubeconfig file of its
  own for the cluster, **the proxy kubeconfig**, with a cache directory next
  to it, both in the data directory; the file names the application as the
  server and holds no credential of the user's kubeconfig; the application
  forwards the tool's requests to the cluster's API server with the
  credentials of the context, and accepts only requests that carry the
  secret of the running application, which it gives the tools it runs
  through their environment and never writes to a file. In the Electron
  build, freelens-proxy and freelens-k8s-proxy do this; in the Tauri build,
  the core does.
- **The version-matched kubectl** is the kubectl the Electron build runs for
  a cluster: the version that `packages/kubectl-versions/build/versions.json`
  maps the cluster's major and minor version to, or the cluster's own
  `major.minor.patch` when the map has none, taken from the download
  directory, downloaded when it is missing, and the bundled kubectl when it
  cannot be had. **The pins** are the digests of
  `packages/kubectl-versions/build/checksums.json`. **The kubectl settings**
  are the preferences the Electron build reads for it: whether to download
  kubectl binaries, the path to a kubectl binary, the download directory and
  the download mirror, a custom mirror included.
- **The kube tools** are what the Electron build gives the tools and
  terminals it runs (C15 of `docs/extensions/api.md`): the kubectl and helm
  to run, for a cluster or for none, and the environment composed for them.
- **The existing tests of this area** are the unit tests of the main side of
  the Electron build, under `packages/core/src`, of the areas R9 of
  `specs/001-tauri-shell-spike/research.md` gives main-kube-tools, and of the
  parts of freelens-proxy and of the proxy kubeconfig that research R20 of
  spec 009 leaves to it: `main/kubectl/kubectl.test.ts`,
  `main/resource-applier/resource-applier.test.ts`,
  `main/kube-tools/kube-tools.test.ts`, `main/__test__/kubeconfig-manager.test.ts`,
  `main/freelens-proxy/with-freelens-proxy-credential-env.test.ts`,
  `main/freelens-proxy/freelens-proxy-token.test.ts`, the cases of
  `main/freelens-proxy/get-cluster-for-request.test.ts` that find the cluster
  of a tool's request on the loopback address, and the cases of
  `main/fetch/download-binary.test.ts` that the kubectl download relies on
  (the progress, a failure in the middle of the body, the stall timeout).
  Left out are the init scripts of a cluster terminal in
  `main/kubectl/kubectl.test.ts`, which belong to spec 005; the cases of the
  proxy kubeconfig that check freelens-k8s-proxy as a process, which has no
  counterpart in the Tauri build; and the cases that concern only Windows.

## Clarifications

### Session 2026-11-27

- Q: Which kubectl actions does the Tauri build's own frame page offer, given that editing and removing a single resource go through the /api-kube proxy of spec 009 and only the Create Resource dock runs kubectl? → A: Create Resource only: the page sends `POST /api/stack` once per object of the manifest, as the dock does (FR-024). `PATCH /api/stack` and the two channels of main-kube-tools are checked by tests and by sending them from a view.
- Q: How does a kubectl the core runs reach a cluster? → A: Through the core, on the loopback address, as in the Electron build: a request without the secret of the run is refused, the address is opened only when a tool first needs it, so that SC-010 of spec 009 still holds for its scenario, and spec 005 and the later areas reuse the same access (FR-015 to FR-017).
- Q: When is the SHA-256 of a version-matched kubectl checked against its pin? → A: When it is downloaded, as in the Electron build. A kubectl already in the download directory, one the Electron build downloaded included, is checked by running it, as the Electron build checks it (FR-009, FR-011).

## User Scenarios & Testing _(mandatory)_

The people served by this feature are the users of the Tauri build, who must
be able to create and change resources of a connected cluster as they do in
the Electron build, with a kubectl of their cluster's version; and the
maintainers of the port, whose later areas (the terminal of spec 005, helm,
port-forward, pod files) run kubectl and helm against a cluster through the
application. Users of the Electron build see no change.

### User Story 1 - Apply a resource from a cluster view (Priority: P1)

A user with a cluster connected writes or pastes a manifest and creates it.
The Tauri build creates the objects as the Electron build does, and shows the
same answer for each: the object created, or kubectl's error.

**Why this priority**: The input names it, and its time is the measure of
success. It is the main use of kubectl from a cluster view.

**Independent Test**: With the kind cluster connected in each build, apply the
same manifests from a cluster frame (one object, several objects, an object
that already exists, an invalid one, one with a `status`, a
`resourceVersion` and a last-applied annotation) and compare the answers and
the objects in the cluster afterwards.

**Acceptance Scenarios**:

1. **Given** a connected cluster, **When** its frame applies a manifest,
   **Then** the objects exist in that cluster as the Electron build creates
   them, and the frame gets the answer the Electron build gives.
2. **Given** a manifest with a `status`, a `resourceVersion` or the
   last-applied annotation, **When** it is applied, **Then** they are left out
   as the Electron build leaves them out.
3. **Given** a manifest kubectl refuses, or a cluster that refuses it,
   **When** it is applied, **Then** the frame gets the error the Electron
   build gives, and nothing else changes.
4. **Given** the cluster's default namespace setting, **When** a manifest
   without a namespace is applied, **Then** its objects go to that namespace,
   or to the namespace of the context when the setting is empty, as in the
   Electron build; and **When** the setting changes, **Then** the next apply
   follows it.
5. **Given** a frame of one cluster, **When** it applies a manifest, **Then**
   only its own cluster gets it, whatever the request says.

---

### User Story 2 - A kubectl of the cluster's version, verified (Priority: P2)

When a cluster is connected and kubectl is run for it, the Tauri build runs
the kubectl the Electron build would run: the version-matched one, downloaded
from the mirror of the settings when it is missing, or the bundled one, or
the user's own when the settings say so. A downloaded kubectl is put in place
and run only when its digest matches its pin; a version without a pin is
never downloaded.

**Why this priority**: The input names it, and Story 1, the terminal and
helm depend on the kubectl it gives. The digest check is the security
guarantee of Principle VI.

**Independent Test**: With clusters of the version the bundled kubectl has,
of another version with a pin, and of a version without a pin, and with a
mirror that serves the right file, a file of another digest, a file cut
short and no file, ask the core for the kubectl of each cluster and compare
the path, the files of the download directory and the problems reported with
the Electron build's.

**Acceptance Scenarios**:

1. **Given** a cluster whose version maps to a pinned version that is not in
   the download directory, **When** kubectl is asked for, **Then** it is
   downloaded from the mirror of the settings, checked against its pin, put
   in place, run once to check its version, and used, as in the Electron
   build, with the phases and the progress reported.
2. **Given** a download whose digest does not match its pin, **When** it
   arrives, **Then** it is neither put in place nor run, nothing of it is
   left in the download directory, an existing kubectl of that version is
   left as it was, and the bundled kubectl is used, with the problem
   reported as in the Electron build.
3. **Given** a cluster whose version maps to a version without a pin for
   macOS on Apple Silicon, **When** kubectl is asked for, **Then** nothing is
   downloaded and the bundled kubectl is used, with the problem reported and
   logged as in the Electron build.
4. **Given** the setting that turns downloading off, **When** kubectl is asked
   for, **Then** the kubectl the settings name, or the bundled one when they
   name none, is used, and nothing is downloaded.
5. **Given** a kubectl of the right version already in the download directory,
   by either build, **When** kubectl is asked for, **Then** it is used without
   a download, after the check the Electron build makes; and **Given** one
   that fails that check, **Then** it is removed and prepared again, as in the
   Electron build.
6. **Given** two callers asking for the same version at once, or another
   Freelens process preparing it, **When** the core prepares it, **Then** it
   is downloaded once and every caller gets the outcome of that one
   preparation, as in the Electron build.
7. **Given** a bundled kubectl that does not run, **When** kubectl is asked
   for, **Then** the core answers as the Electron build does.

---

### User Story 3 - The core answers every channel and route of main-kube-tools (Priority: P3)

The extension API of the Electron build applies and deletes lists of
manifests through `kubectl-apply-all` and `kubectl-delete-all`, and
`PATCH /api/stack` patches a resource through kubectl. The core answers each
as the Electron build's main side does.

**Why this priority**: The input asks for every channel of the area, and the
channel list is complete only when each has an answer. It depends on
Stories 1 and 2.

**Independent Test**: From a view, send each channel and route of
main-kube-tools with the same input to both builds (a cluster of the catalog,
one it does not have, the default and other extra arguments, manifests
kubectl accepts and refuses) and compare the answers and the cluster
afterwards.

**Acceptance Scenarios**:

1. **Given** a list of manifests and extra arguments, **When** a view sends
   `kubectl-apply-all` or `kubectl-delete-all`, **Then** the objects are
   applied or deleted in the named cluster, and the view gets the answer the
   Electron build gives: kubectl's output, or the part of kubectl's error the
   Electron build keeps.
2. **Given** a cluster id the catalog does not have, **When** a view sends
   either channel, **Then** it gets the error the Electron build gives, and
   nothing runs.
3. **Given** a resource and a JSON patch, **When** a frame sends
   `PATCH /api/stack`, **Then** the resource of its own cluster is patched,
   and the frame gets the answer the Electron build gives, kubectl's error
   included.
4. **Given** a frame of one cluster, **When** it names another cluster on
   either channel, **Then** the core refuses it and changes nothing.

---

### User Story 4 - Tools reach a cluster through the application (Priority: P4)

Every tool the core runs against a cluster (kubectl for Stories 1 and 3, and
later the terminal, helm and port-forward) reaches that cluster, and no
other, through the core, without being given any credential of the user's
kubeconfig, as in the Electron build.

**Why this priority**: Stories 1 and 3 need it, and spec 005 and the later
areas take it from this feature. Its checks are the security guarantees of
the access.

**Independent Test**: With a connected cluster, read its proxy kubeconfig and
the environment the core gives kubectl, run requests with and without the
secret, for that cluster and for another, and disconnect the cluster; compare
with the Electron build.

**Acceptance Scenarios**:

1. **Given** a connected cluster, **When** a tool the core runs uses the
   proxy kubeconfig, **Then** its requests reach that cluster's API server
   with the credentials of the context, through the cluster's proxy setting,
   as the /api-kube proxy of spec 009 reaches it.
2. **Given** a request that does not carry the secret of the running
   application, **When** it reaches the core, **Then** it is refused before
   any cluster gets it.
3. **Given** the proxy kubeconfig and the environment of a tool, **When** they
   are read, **Then** they hold no token, password, key, certificate of the
   user, nor anything a credential plugin returned; and the secret is in the
   environment only.
4. **Given** a connected cluster, **When** it is disconnected, **Then** a tool
   using its proxy kubeconfig is refused until the cluster is connected again,
   as in the Electron build; and **When** it is deleted or leaves the catalog,
   **Then** its proxy kubeconfig and cache directory are removed.
5. **Given** a cluster whose kubeconfig file or context changes, **When** a
   tool runs next, **Then** it reaches the cluster with the new content, as
   the /api-kube proxy does.

---

### User Story 5 - As fast as the Electron build (Priority: P5)

On the kind cluster, a resource applied from a cluster frame exists no later
in the Tauri build than in the Electron build.

**Why this priority**: The input names this measure, and the port's goal is
to be faster. It is measured once the other stories work.

**Independent Test**: Run the measurement of SC-002 on the kind cluster with
each build, on the same machine, the Tauri build in its own pages (FR-024),
and compare the medians.

**Acceptance Scenarios**:

1. **Given** the kind cluster connected, **When** the first manifest after the
   connection is applied, **Then** its object exists no later than in the
   Electron build.
2. **Given** a manifest already applied in the same connection, **When** a
   further one is applied, **Then** its object exists no later than in the
   Electron build.

---

### Edge Cases

- A cluster is asked to apply while it is not connected: the core answers as
  the Electron build does, and does not connect it on the view's behalf.
- The cluster's version is unknown or cannot be parsed: the version of the
  bundled kubectl is used, as in the Electron build.
- The mirror does not answer, answers an error, sends nothing for 30 s, or
  sends an empty file: the download fails, nothing of it stays, and the
  bundled kubectl is used, with the problem the Electron build reports.
- A custom mirror is chosen but left empty, or has trailing slashes: the
  mirror the Electron build uses for that setting is used.
- The download directory setting names a directory that does not exist, or
  one shared with another Freelens installation: the core creates it or
  waits on the other's preparation, as the Electron build does.
- The Tauri build quits in the middle of a download: no partial file is left
  where kubectl is looked for.
- The cluster is disconnected while kubectl runs for it: the command fails as
  in the Electron build, and the temporary files of the manifests are
  removed.
- Many manifests, or a large one, are applied at once: they reach kubectl
  whole, as in the Electron build.
- `kubectl delete` waits for the objects to be gone: the requests it makes to
  follow them reach the cluster through the core as its other requests do.
- The proxy kubeconfig was removed by something else while the cluster is
  connected: it is written again on the next use, as in the Electron build.
- A manifest is written to a file for kubectl: the file is readable by the
  user alone and removed once kubectl ends, whether it succeeded or not.

## Requirements _(mandatory)_

### Functional Requirements

#### Applying and patching

- **FR-001**: The core MUST answer `POST /api/stack` of a cluster frame's host
  by applying the manifest to the frame's own cluster as the Electron build
  does: the same fields left out, the same kubectl arguments in effect (JSON
  output included), the same answer on success, and the error the Electron
  build gives on failure. Where the Electron build's error quotes its own YAML
  parser, for a manifest that is not one YAML document (empty, `null`, not
  YAML, or several documents), the core MUST answer with the same status and
  its own text naming the same cause.
- **FR-002**: The core MUST answer `PATCH /api/stack` of a cluster frame's host
  by patching the named resource of the frame's own cluster as the Electron
  build does: a JSON patch, in the named namespace when one is given, with
  the same answer on success and the same failure otherwise; and refuse a
  body the Electron build's route refuses.
- **FR-003**: The core MUST answer `kubectl-apply-all` and `kubectl-delete-all`
  as the Electron build does: every manifest of the list to kubectl at once,
  the view's extra arguments, `-o json` when apply gets none, the answer of a
  cluster the catalog does not have, and, on failure, the part of kubectl's
  error the Electron build keeps.
- **FR-004**: The routes of main-kube-tools MUST take the cluster from the
  frame's host, never from the request (FR-006 of spec 004), and be in the
  audience of the cluster frames only. A channel of main-kube-tools MUST be
  refused, and run nothing, when a cluster frame names a cluster other than
  its own; the main window may name any cluster of the catalog, as in
  FR-026 of spec 009.
- **FR-005**: The manifests the core writes for kubectl MUST be readable by the
  user alone and removed when kubectl ends, whatever its outcome, as in the
  Electron build.
- **FR-006**: kubectl MUST run with the proxy kubeconfig and its cache
  directory of the cluster, the default namespace of FR-014, and the
  environment the Electron build gives it, built on the environment of the
  shell sync of spec 009.

#### The version-matched kubectl

- **FR-007**: The core MUST choose the kubectl version for a cluster as the
  Electron build does, from the cluster's version recorded by spec 009 and
  `packages/kubectl-versions/build/versions.json`, falling back to the
  cluster's own `major.minor.patch`, and to the bundled kubectl's version
  when the cluster's cannot be parsed.
- **FR-008**: The core MUST give the kubectl to run as the Electron build does:
  with downloading turned off, the kubectl the settings name or else the
  bundled one; otherwise the version-matched kubectl in the download
  directory the settings name, or the application's own, prepared when it is
  missing, and the bundled kubectl when it cannot be prepared; and the
  Electron build's answer when the bundled kubectl does not run.
- **FR-009**: The core MUST NOT download a version that has no pin for macOS on
  Apple Silicon, and MUST put a downloaded kubectl in place, and run it, only
  when the SHA-256 digest of the bytes received equals its pin. A download
  that does not match, fails or is empty MUST leave nothing where kubectl is
  looked for and MUST NOT change a kubectl already there.
- **FR-010**: The core MUST download kubectl from the mirror the settings
  choose, a custom mirror included, at the address the Electron build builds,
  through the proxy settings the Electron build downloads with, and give up
  when no data arrives for 30 s, as the Electron build does.
- **FR-011**: The core MUST check a kubectl it finds in the download directory,
  or has just downloaded, as the Electron build does before using it, and
  remove a downloaded one that fails the check; and MUST put the bundled
  kubectl in place of the version-matched one when their versions are the
  same, as the Electron build does.
- **FR-012**: The core MUST prepare each version once at a time: callers in
  the core that ask at once wait for the same preparation and get its
  outcome, and another Freelens process, of either build, that prepares the
  same version in the same directory is waited for through the lock the
  Electron build takes, and its outcome used.
- **FR-013**: The core MUST report the phases (waiting for another process,
  downloading, verifying), the download progress and each problem of a
  preparation with the texts the Electron build reports, to the area that
  asks for kubectl, and log them as the Electron build logs them.

#### The access through the application

- **FR-014**: The core MUST give each connected cluster a proxy kubeconfig and
  its cache directory, written when a tool first needs them, in the place
  and with the permissions the Electron build uses: one context, named as the
  cluster's context, whose namespace is the cluster's default namespace
  setting or else the context's own; written again when that setting changes
  and when the file has gone; kept while the cluster is disconnected, as the
  Electron build keeps it, its requests being refused (FR-016); removed, with
  the cache directory, when the cluster is deleted or leaves the catalog.
- **FR-015**: A tool that runs with the proxy kubeconfig and the environment
  the core gives it MUST reach the API server of that cluster, and no other,
  for every request the Electron build's access forwards for a tool, the
  streamed answers of a watch included; with the credentials of the context
  and the cluster's proxy setting, as the /api-kube proxy of spec 009 reaches
  it. Upgrade requests (exec, attach, port-forward) come with the areas that
  need them.
- **FR-016**: The core MUST refuse, before it reaches any cluster, every
  request of the access that does not carry the secret of the running
  application, and every request for a cluster that is not connected, as the
  Electron build refuses them. The secret MUST change with each start, reach
  only the tools the core runs, through their environment, and never be
  written to a file or the log.
- **FR-017**: The access MUST accept connections from the same machine only,
  and MUST NOT listen on any network address before a tool first needs to
  reach a cluster, so that the scenario of spec 009, which runs no tool,
  still finds no listening port (SC-010 of spec 009).
- **FR-018**: No proxy kubeconfig, environment, answer or message of this
  feature MUST carry a credential of the user's kubeconfig: a token, a
  password, a client key or certificate, or what a credential plugin
  returned (FR-007 of spec 009).

#### The kube tools

- **FR-019**: The core MUST give, for a cluster or for none, the kubectl, the
  helm and the environment C15 describes, composed from a base environment
  the caller gives, as the Electron build composes them: the `PATH` order,
  each directory once and no empty entry, `KUBECONFIG` and `KUBECACHEDIR` of
  the proxy kubeconfig in place of every kubeconfig variable of the user's
  for a cluster, the secret of FR-016 for a cluster only, the proxy setting
  as `HTTPS_PROXY`, `localhost` and `127.0.0.1` in `NO_PROXY`, and no
  `DEBUG`. The base environment is not changed.
- **FR-020**: The kube tools for a cluster MUST be refused when the cluster is
  not in the catalog or not connected, as C15 says, and MUST NOT connect it.

#### The channels and the tests

- **FR-021**: Each channel of main-kube-tools MUST be answered by the core, and
  the channel list MUST say so, with any channel this feature adds, renames
  or stops sending, in the columns the list requires. The routes of
  main-kube-tools MUST be in the table of routes of spec 004.
- **FR-022**: The core MUST log each kubectl it runs, its preparation and each
  failure as the Electron build does, in the core's log of spec 007, never
  with the secret or a credential.
- **FR-023**: The behaviour that the existing tests of this area check MUST
  hold in the core, shown by tests of the core that check the same
  behaviour: the choice of the version, the download and its digest check,
  the preparation shared between callers and processes and its reports, the
  kubectl to run under each setting, the apply, patch, apply-all and
  delete-all commands and their answers, the proxy kubeconfig and its
  removal, the environment of the kube tools, and the secret.

#### What the user sees in the Tauri build

- **FR-024**: At the end of this feature, a user of the Tauri build MUST be able
  to apply a manifest to a connected cluster in its own frame page (spec 004,
  FR-029 of spec 009), with the requests the Electron build's Create Resource
  dock sends (one per object of the manifest), and see what the dock shows
  for each answer: the kind and name of the object created, or the error. The
  page uses only the route the renderer uses, so that the renderer's own
  dock replaces it, in the spec that runs the renderer, without a change of
  the core. The times of Story 5 are measured in it.

#### The Electron build

- **FR-025**: The Electron build MUST keep its behaviour, its files and its
  channels, freelens-k8s-proxy included, and its extension API MUST NOT
  change (Principle III of the constitution).
- **FR-026**: The Electron build MUST keep building, and MUST pass its unit and
  integration tests (Principle VII). An existing test MUST NOT be removed or
  weakened to make it pass.

### Key Entities

- **Version-matched kubectl**: the kubectl of a version, in the download
  directory under that version; prepared once, verified against its pin when
  downloaded, shared by both builds.
- **Pin**: the SHA-256 digest of a kubectl version for a platform and an
  architecture, in `packages/kubectl-versions/build/checksums.json`.
- **Preparation**: the work of making one version ready, shared by the callers
  that ask at once; reports phases, progress and problems.
- **Proxy kubeconfig**: the kubeconfig file and cache directory of one connected
  cluster that tools run with; holds no credential of the user's.
- **Access secret**: the value of one run of the application that a tool's
  request carries to be accepted; only in the environment of the tools.
- **Kube tools**: the kubectl, helm and environment given to a tool or terminal,
  for a cluster or for none.
- **Channel or route of main-kube-tools**: one row of the channel list's section
  "main-kube-tools", or one of the two routes of `/api/stack`, with the core's
  answer.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: Applying the same manifests from a cluster frame of each build to
  the kind cluster (one object, several, one that exists, an invalid one, one
  with the fields of FR-001), and sending each channel and route of
  main-kube-tools with the same input, gives the same answers and leaves the
  cluster in the same state in both builds; answers that name the
  application's own paths may differ in those paths only.
- **SC-002**: Over five runs on the kind cluster, each starting the build and
  connecting the cluster, the median time from the frame sending a manifest
  of one new ConfigMap to the ConfigMap existing in the API server is no
  longer in the Tauri build than in the Electron build, both for the first
  apply after the connection and for a second one, measured the same way on
  the same machine and recorded in `specs/baseline.md`.
- **SC-003**: For every pinned version, platform and architecture the tests
  use, a download whose digest differs from its pin by one byte is never run
  or put in place; a version without a pin is never requested from the
  mirror; and in both cases the bundled kubectl is used and the problem
  reported. Shown by tests of the core with a local mirror.
- **SC-004**: With the kind cluster and a cluster of another Kubernetes minor
  version, the Tauri build runs the same kubectl version as the Electron
  build for each, downloads it at most once into the same place, and either
  build uses the kubectl the other downloaded.
- **SC-005**: A review of the channels of main-kube-tools in the channel list,
  and of the routes of `/api/stack`, finds, for each, a test of the core that
  shows its answer.
- **SC-006**: Each behaviour the existing tests of this area check has a test of
  the core that checks the same behaviour, and the tests of the core pass.
- **SC-007**: With kubeconfig files whose contexts hold tokens, client
  certificates and keys, and one that uses a credential plugin, none of the
  proxy kubeconfigs, the environments given to kubectl, the answers of the
  routes and channels of main-kube-tools, and the log contains any of them;
  and the secret of FR-016 is in no file and not in the log.
- **SC-008**: A request to the access without the secret, with a wrong secret,
  or for a cluster that is not connected, reaches no API server; and after a
  cluster is disconnected, a request with its proxy kubeconfig reaches no API
  server.
- **SC-009**: Running the scenario of spec 009, which applies nothing, the Tauri
  build still listens on no network port; after a manifest is applied, it
  listens on the loopback address only.
- **SC-010**: The Electron build builds, and its unit and integration tests
  pass, with no existing test removed or weakened.

## Assumptions

- The behaviour to match is that of the Electron build's main side on macOS:
  `main/kubectl`, `main/resource-applier`, the routes of
  `main/routes/resource-applier`, `main/kube-tools`, the proxy kubeconfig of
  `main/kubeconfig-manager` and of `main/cluster` (`load-proxy-kubeconfig`,
  `remove-proxy-kubeconfig`, the reaction on the default namespace), and the
  part of `main/freelens-proxy` that carries a tool's requests: the secret,
  its environment and the `127.0.0.1/<cluster id>` route. What the Electron
  build does only on Windows or Linux has no counterpart on macOS.
- In the Electron build, editing a resource and removing one from the resource
  views go through the /api-kube proxy, which spec 009 ports; only applying a
  manifest from the Create Resource dock goes through kubectl. `PATCH
  /api/stack` has no sender among the core's views, and the two channels of
  main-kube-tools have only the extension API's `ResourceStack` as sender,
  which the Tauri build does not have (Principle VII). The core answers them
  because the input asks for every channel of the area, as spec 009 answers
  `execute-on-cluster`; they are checked by tests and by sending them from a
  view, not from the pages of FR-024.
- "Applying, patching and deleting resources" is read as the routes and
  channels of main-kube-tools, which run kubectl. The edit and remove actions
  of the renderer's resource views need no change of the core, and their
  pages in the Tauri build come with the spec that runs the renderer
  (Clarifications).
- The Electron build checks a kubectl's digest when it downloads it, not each
  time it uses a kubectl already in the download directory, which it checks
  by running it. "Used only when its digest matches, as in the Electron build"
  is read the same way (FR-009, FR-011, Clarifications).
- The two builds use the same data directory and download directory
  (FR-001 of spec 007), but never at the same time on the same data
  directory (FR-023 of spec 007). A custom download directory may still be
  shared with another installation, which FR-012 covers.
- The Electron build writes the proxy kubeconfig when it connects a cluster,
  because its own requests to the cluster go through it. The core reaches
  the API server without it (spec 009), so it writes the file when a tool
  first needs it (FR-014, FR-017); what a tool finds while the cluster is
  connected is the same.
- The access through the application needs a listening address on the same
  machine (Clarifications), because kubectl and helm reach a server only over
  the network;
  spec 009 opened none because nothing of its own ran a tool (FR-018 and
  SC-010 of spec 009). How the core listens, the transport and the
  certificate are for the plan, within FR-015 to FR-017. The command that
  hands the secret to kubectl as a credential, which freelens-k8s-proxy is in
  the Electron build, is for the plan as well, since the Tauri build does not
  ship freelens-k8s-proxy (research R8 of spec 001).
- The kube tools of FR-019 have no caller in the Tauri build at the end of this
  feature: the terminal of spec 005 is their first. They are checked by
  tests of the core. The environment of a login shell they start from, and
  the shell init scripts of a cluster terminal, come with main-shell-env and
  spec 005.
- The app event bus, which the Electron build tells of each apply and patch,
  is not ported (research R20 of spec 009).
- The kind cluster runs Kubernetes v1.37.0, whose version maps to the version
  of the bundled kubectl or one near it; the download path is checked with a
  cluster of another minor version (SC-004) and with a local mirror in the
  tests (SC-003), never against the user's own clusters or kubeconfig files.
- "The time from applying a resource to the object existing" is read as the
  time from the frame sending the manifest to the object being in the API
  server, observed the same way in both builds; how it is observed is for the
  plan.
- Tests and measurements sync only the kubeconfig of the kind cluster, or the
  files made for them, in a data directory of their own, so neither build
  reads the user's own `~/.kube` (`specs/baseline.md`).
- kubectl's output and errors are English text that the views show as they
  are; the core passes the same text.
- Depends on the channels of `specs/002-messaging-for-tauri`, the routes of
  `specs/004-cluster-frames`, the stores, settings and log of
  `specs/007-main-foundation`, the catalog of `specs/008-main-catalog`, and
  the connection, the cluster's version, the shell sync and the access to the
  API server of `specs/009-main-cluster-connection`.
