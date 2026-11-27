# Research: Main Kube Tools

Findings are marked **Verified** when read in the sources named or seen by
running them, **Inference** when deduced from code that was read but not run,
and **Unverified** when they rest on documentation, memory or reasoning that
this research did not check. Paths of the Electron build are relative to
`packages/core/src/`; paths of the core to `freelens-tauri/src-tauri/`.

## R1. What this feature ports, and where it goes

**Finding** (Verified, R9 of `specs/001-tauri-shell-spike/research.md`, R20 of
`specs/009-main-cluster-connection/research.md` and the sources): the area is
`main/kubectl`, `main/resource-applier`, `main/routes/resource-applier`,
`main/kube-tools`, the proxy kubeconfig of `main/kubeconfig-manager` and of
`main/cluster/{load,remove}-proxy-kubeconfig.injectable.ts`, and the part of
`main/freelens-proxy` that carries a tool's requests: the token, its
environment and the `127.0.0.1/<cluster id>` route. The core has none of it:
no TCP listener outside a test, no TLS server, no certificate generation, no
streaming download, no kubectl path; it has the bundled helm's path
(`src/foundation/paths.rs:230-235`) and the payload `payload/arm64/kubectl`
that `tauri.conf.json` ships.

**Decision**: a module directory `src/kube_tools/`, with `Clusters` of spec
009 underneath it:

| Module                           | Ports                                                                          |
| -------------------------------- | ------------------------------------------------------------------------------ |
| `kube_tools/mod.rs`              | `KubeTools`, the shared handle; `register()` of the routes and channels        |
| `kube_tools/kubectl.rs`          | `Kubectl`: the version, the path, the preparation and its reports (R5, R6)     |
| `kube_tools/access.rs`           | the loopback listener, its certificate, the secret and the forwarding (R2, R3) |
| `kube_tools/proxy_kubeconfig.rs` | the proxy kubeconfig of a cluster and its cache directory (R4)                 |
| `kube_tools/applier.rs`          | apply, patch, apply-all, delete-all; the routes and the channels (R8, R10)     |
| `kube_tools/env.rs`              | the kube tools of C15 and the environment of a tool (R9)                       |
| `foundation/download.rs`         | gains a binary download with progress and a stall limit (R7)                   |
| `foundation/lockfile.rs`         | the proper-lockfile lock, moved out of `cluster/kubeconfig_edit.rs` (R6)       |

The frame page gains a Create action (R11).

## R2. How a tool reaches a cluster

**Finding** (Verified, `main/freelens-proxy/freelens-proxy.ts:127-336,462-570`,
`get-cluster-for-request.injectable.ts:18-46`, `allowed-request.ts:13-47`,
`main/cluster/freelens-proxy-cluster-url.injectable.ts:17`,
`main/start-main-application/runnables/setup-freelens-proxy-certificate.injectable.ts:16-50`):

- freelens-proxy listens on `127.0.0.1`, port 0, over TLS, HTTP/2 with
  HTTP/1.1 allowed. Its certificate is made at each start, in memory:
  self-signed, `CN=Freelens Certificate Authority`, `cA:true`, SAN
  `*.renderer.freelens.app`, `renderer.freelens.app`, `localhost` and IP
  `127.0.0.1`; the same PEM is the server's certificate and the proxy
  kubeconfig's `certificate-authority-data`.
- A cluster's server is `https://127.0.0.1:<port>/<cluster id>`. A request
  whose authority starts with `127.0.0.1` names its cluster by the first path
  segment, which is replaced by `/api-kube`; then, in order: `Cache-Control:
  no-store`; the host must be `127.0.0.1` with a port, the origin absent,
  else `403` `Forbidden` (`text/plain`); the token, `Authorization: Bearer
  <token>`, must match, else the same `403`; `Authorization`, `Cookie` and
  `Origin` are removed; a disconnected cluster gets the `503` `Status` of R9
  of spec 009; then the request goes to freelens-k8s-proxy with the limits of
  R9 and R10 of spec 009 (30 s, 4 h for `watch` or `follow`), and a `3xx`
  `Location` is rewritten back onto `/<cluster id>`.
- An id the catalog does not have is not rewritten, so no token check runs and
  the request falls through to the static routes (Inference: a `GET` then
  gets `index.html`, other methods `404`; no test covers it).
- Upgrade requests (exec, attach, port-forward) take another path, which this
  feature does not port (R16).

**Finding** (Verified by running the bundled kubectl 1.37.2 against a local
server, with the kubeconfig and environment of R3; the script is in the
session's scratch directory, not in the repository): over plain HTTP,
kubectl sends no credential at all, neither a static `token` nor an `exec`
one, and does not even run the plugin; over HTTPS with the server's
certificate as `certificate-authority-data`, it runs the plugin, reads the
token from its own environment through it, and sends `Authorization: Bearer
<token>`. With `HTTPS_PROXY` pointing at a closed port, the request to
`127.0.0.1` still went direct. Against a server that offers no ALPN, kubectl
spoke HTTP/1.1.

**Finding** (Verified, `Cargo.lock` and the registry sources): hyper 1.12 is
built with `client` and `http1` only; its `server` feature adds `httpdate`,
the one crate it needs that the lock lacks. tokio-rustls 0.26.6 and rustls
0.23.46 with ring are direct dependencies already. No crate that makes a
certificate is in the lock (no rcgen, no openssl).

**Decision**:

- `kube_tools/access.rs` binds `127.0.0.1:0` the first time a proxy
  kubeconfig is written (R4), never before, and keeps the listener until
  quit (FR-017). It serves HTTP/1.1 over TLS with hyper's `server` and
  `http1` features and tokio-rustls's acceptor, offering only `http/1.1` in
  ALPN (h2 is not in the lock, as R2 of spec 009 found).
- The certificate is made at each start, in memory, with `rcgen` on ring:
  ECDSA P-256, self-signed, `cA:true`, SAN IP `127.0.0.1` and `localhost`,
  valid one year, as the Electron build's but for its key type and the
  renderer names, which no frame uses here. Verified when added (`rcgen`
  0.14.10, `default-features = false`, features `crypto` and `ring`): the
  build gains `rcgen`, `yasna` and hyper's `httpdate`, nothing else
  (`cargo tree --locked -e normal`); `time`, `zeroize`, `ring` and
  `rustls-pki-types` were locked already. `Cargo.lock` also records rcgen's
  optional `x509-parser` and its dependencies (`asn1-rs`, `asn1-rs-derive`,
  `asn1-rs-impl`, `bit-vec`, `data-encoding`, `der-parser`, `lazy_static`,
  `minimal-lexical`, `nom`, `num-bigint`, `num-integer`, `oid-registry`,
  `rusticata-macros`, `synstructure`), as Cargo locks optional dependencies;
  none of them is built. Made by hand with ring, the certificate's DER would
  be code of our own to review; shelling out to `openssl` would put a private
  key in a file.
- The checks and answers are those of the Electron build above, in the same
  order, over the request's `Host` (HTTP/1.1 has no `:authority`): a
  normalized path (R9 of spec 009), the host `127.0.0.1:<port>`, no `Origin`,
  the secret, the cluster. An id the catalog does not have gets `404` `Not
  Found` after the secret check, rather than the Electron build's fall
  through to its static files, since the core serves no files there.
- Forwarding reuses spec 009: `Clusters::client(id)` and `ClusterClient::send`,
  the request header rules of `cluster/api_kube.rs` (which drop
  `Authorization`, so the secret never reaches the API server and an incoming
  `Authorization` never passes kube's client-certificate path), `no-store`,
  the `Location` rewrite onto `/<cluster id>`, the `500` before the head and
  the plain end after it, and the inactivity limits, 30 s and 4 h for a watch.
  Unlike `/api-kube/`, the answer streams: hyper's body is fed from kube's
  body chunk by chunk, so a watch reaches kubectl as it comes.
- An upgrade request gets `400` with a `Status` saying that upgrades through
  the application are not available yet; spec 005 and main-port-forward
  replace that answer.

## R3. The secret and the credential command

**Finding** (Verified, `main/freelens-proxy/freelens-proxy-token.injectable.ts:12-36`,
`freelens-proxy-token.ts:14-88`, `main/freelens-k8s-proxy/freelens-k8s-proxy-credential-command.injectable.ts:24-30`):
the token is 32 random bytes in hex, made once per start, in memory; tools
get it as `FREELENS_PROXY_TOKEN`; `tokenMatches` refuses an empty value and
compares the SHA-256 of both with `timingSafeEqual`. The proxy kubeconfig's
user runs `<resources>/arm64/freelens-k8s-proxy credential` as an `exec`
plugin (`client.authentication.k8s.io/v1`, `interactiveMode: Never`). The
source of that subcommand is not in this repository; what it prints is
Unverified.

**Decision**:

- The secret is 32 bytes from `getrandom` (0.3.4, in the lock, made direct),
  in hex, made at startup, held only in memory. It is compared as the
  Electron build compares it: SHA-256 of both, then a comparison that does not
  stop at the first difference. It reaches only the environment of the tools
  the core starts, as `FREELENS_PROXY_TOKEN`, so the variable a terminal or an
  extension of the Electron build sees keeps its name.
- The credential command is `/bin/sh -c` with a `printf` of an
  `ExecCredential` (`client.authentication.k8s.io/v1`, `status.token` from
  `$FREELENS_PROXY_TOKEN`), as the spike of R2 ran it. The token is hex, so
  the JSON needs no escaping. No binary is added, the kubeconfig holds no
  secret, and a copy of the file run outside Freelens has no token to send.
  **Rejected**: the application's own executable with a `credential`
  argument, which would start the whole Tauri binary for each kubectl run;
  `tokenFile`, which writes the secret to a file (FR-016).

## R4. The proxy kubeconfig

**Finding** (Verified, `main/kubeconfig-manager/kubeconfig-manager.ts:87-204`,
`main/cluster/cluster-connection.injectable.ts:254-270,377-401,424`,
`disconnect-clusters-removed-from-catalog.injectable.ts:31-52`):

- `<data>/proxy-kubeconfigs/` (mode `0700`) holds `kubeconfig-<id>` (`0600`)
  and the cache directory `kubecache-<id>` (umask default). The file has one
  cluster and one context named as the cluster's context, the server of R2,
  `insecure-skip-tls-verify: false` and the certificate's data, the user
  `proxy` with the `exec` of R3, and the namespace of the cluster's
  `defaultNamespace` setting, else the context's own.
- It is written when missing on the next use (`ensurePaths` checks the file
  each time), and its path is only logged. The Electron build uses it at
  every connection, for its own accessibility requests (line 424).
- It is written again when `defaultNamespace` changes, and removed with its
  cache directory when the cluster leaves the catalog while it is still in
  the cluster store. A disconnect keeps it; quitting keeps it. A cluster
  deleted through `delete-cluster` is gone from the store by the time the
  catalog drops it, so its file is left behind (Inference from line 43:
  `getClusterById` finds nothing and the loop goes on).

**Decision**: `kube_tools/proxy_kubeconfig.rs` writes the same file in the
same place with the same modes, the cache directory `0700`. It differs in what
R2 and R3 change (the server's port and certificate, the `exec` command), and
in when it is written: on the first use by a tool, since the core's own
requests do not go through it (spec 009), which keeps the listener closed in
spec 009's scenario. It is written again when the cluster store's
`defaultNamespace` of a cluster with a file changes (`Stores::on_change` with
the cluster store), and removed with its cache directory when the catalog
drops the cluster (`CatalogEvent::ClusterRemoved`) or the cluster store loses
its entry, deletes included: the Electron build's leftover file serves no one.
Quitting removes nothing; the next start writes each file again on first use,
with the new port, certificate and secret, so an old file reaches nothing.

## R5. The version of kubectl and the pins

**Finding** (Verified, `packages/kubectl-versions/index.ts`,
`build/versions.json`, `build/checksums.json`, `main/kubectl/version-map.injectable.ts:18-21`,
`kubectl-checksums.injectable.ts:13-50`, `freelens/package.json:56-62`,
`freelens/binaries.lock.json:31-41`):

- `versions.json` is a list of `[minor, version]` pairs, `1.22` to `1.37`
  (`1.35.10`, `1.36.6`, `1.37.2`; no `1.38`); the main side imports it at
  build time. The map adds the bundled kubectl's minor last, so it wins.
- `checksums.json` is `{version: {"<platform>/<arch>": {url, sha256}}}`, the
  arch spelled `x64` or `arm64`; `darwin/arm64` is pinned for each mapped
  version above.
- The bundled kubectl is `1.37.2` (`config.bundledKubectlVersion`); its
  `binaries.lock.json` digest for `darwin/arm64` equals the pin of `1.37.2`.
- The download URL is `<mirror>/v<version>/bin/darwin/arm64/kubectl`; the
  default mirror is `https://dl.k8s.io/release`, `custom` uses
  `downloadCustomMirror` trimmed of trailing slashes, or the default when
  empty.
- The kind cluster runs Kubernetes 1.37.0, which maps to `1.37.2`, the
  bundled version: no download happens there; a 1.36 cluster maps to
  `1.36.6`, which is downloaded.

**Decision**: `kube_tools/kubectl.rs` embeds `versions.json`, `checksums.json`
and the `config` block of `freelens/package.json` with `include_str!`, parsed
once, so the core and the Electron build read the same files at the same
commit and a change of either rebuilds the core. The choice of the version
is `Kubectl`'s constructor, ported line for line: the cluster's version from
its cluster store entry (`metadata.version`, which spec 009 records), parsed
as semver, the map by `major.minor`, else `major.minor.patch`, else the
bundled version.

## R6. Preparing kubectl

**Finding** (Verified, `main/kubectl/kubectl.ts`,
`node_modules/.pnpm/proper-lockfile@4.1.2/…/lib/lockfile.js`):

- `getPath`: with `downloadKubectlBinaries` off, `kubectlBinariesPath` or the
  bundled path; else the bundled kubectl is run (`version --client --output
  json`) on every call; when it does not run, the bare name `kubectl`, with a
  problem reported (or a rejection for a caller that asks for one); else
  `ensureKubectl`, the version-matched path or the bundled one.
- `ensureKubectl` shares one preparation per version directory in the
  process, replaying the phase and the problems to a caller that joins.
  The preparation: no pin, a problem and `false`; `mkdir` of the version
  directory; the lock of the directory; when the version is the bundled one,
  the bundled file copied in (`0755`); the file checked by running it (its
  `clientVersion.gitVersion` must be the version, else it is deleted when it
  is the downloaded one); a download when needed, then a check without the
  version. Each failure reports its own text and falls back to the bundled
  kubectl.
- The download: phase `Downloading kubectl v<version> ...`; a stall limit of
  30 s; an empty body refused; the bytes written to `<path>.download-<16 hex>`
  (`wx`, `0600`), their SHA-256 compared with the pin, `chmod 0755`, then a
  rename onto the path (retried only for Windows' error codes); the temporary
  file removed on any failure.
- The lock is proper-lockfile's: the directory `<real path>.lock` made with
  `mkdir`, stale after 10 s by its mtime, touched every 5 s; held and not
  stale is `ELOCKED`. kubectl tries once, then reports `Waiting for another
  Freelens process to prepare kubectl v<version> ...` and retries 300 times,
  backing off by 1.5 from 200 ms to 2 s.

**Finding** (Verified, `src/cluster/kubeconfig_edit.rs:22-25,82-243`): spec 009
implemented the same lock (`STALE`, `TOUCH_EVERY`, `acquire`), failing at once
when it is held.

**Decision**: `kube_tools/kubectl.rs` ports `getPath`, `ensureKubectl`,
`prepareKubectl`, `checkBinary`, `checkBundled` and `downloadKubectl` with
their texts, logs and fallbacks; Windows' retries are left out. Preparations
are shared in a map keyed by the version directory, each a shared future
with its listeners, which replay the current phase and the problems as the
Electron build's `ProgressListeners` do. The lock moves to
`foundation/lockfile.rs`, unchanged for the kubeconfig edits, and gains the
retrying acquisition above, so that both builds, and two installations
sharing a download directory, exclude each other (Inference: neither looks at
anything but the lock directory). The bundled kubectl's path is
`resources()/arm64/kubectl`, beside helm's.

**Finding** (Verified by the first measurement of R13, T017, and by timing
`kubectl version --client` from a shell): the first run of a kubectl file
macOS has not run before takes 440 to 700 ms, whichever build or tool copied
it (`cp`, `cp -c`, Node's `copyFile` with and without `COPYFILE_FICLONE`),
and 23 to 37 ms afterwards; the bundled kubectl itself, already run by the
check of `getPath`, takes 37 ms. A hard link to the bundled kubectl took
358 ms on its first run. On the kind cluster, the first apply of the Tauri
build spent 615 of its 713 ms (median) in the preparation, copy and check,
against 599 ms in all for the Electron build.

**Decision** (after that measurement): when the version is the bundled one,
the core puts a hard link to the bundled kubectl into the version directory,
and copies it, as the Electron build does, only where a link cannot be made,
as across volumes or out of a translocated application. The file has the
same content and path either way, so the Electron build finds what it
expects; nothing writes through the link, since both builds replace the file
only by a rename and copy only onto a missing path.

## R7. The download

**Finding** (Verified, `main/fetch/download-binary.injectable.ts`,
`proxy-fetch.injectable.ts:24-29`, `https-agent.injectable.ts:29-39`,
`common/fetch/timeout-controller.ts:41-55`): undici `fetch` through the
application's `httpsProxy` setting and `allowUntrustedCAs`, with the default
and system certificate authorities; no environment proxy; redirects followed
(Inference: undici's default); the stall timer armed before the head and
re-armed by each chunk, aborting with `Operation stalled: no progress for
<formatDuration(30000)>`; a non-2xx status fails with its status text;
progress `{transferred, total?}`.

**Finding** (Verified, `src/foundation/download.rs:33,131,334,485-507`): the
core's download serves `download-json` with the same proxy and trust
settings and up to 20 redirects, but collects the body whole, with only an
overall timeout.

**Decision**: `foundation/download.rs` gains `download_binary(url, progress,
stall)`, on the same private connection, proxy and trust code: the stall
limit before the head and between chunks, progress per chunk with the
`Content-Length` as total when present, the status text of a non-2xx answer,
redirects as `download-json` follows them. Transport errors are the core's
own text, as R2 of spec 009 allows for the client.

## R8. Applying, patching, applying and deleting all

**Finding** (Verified, `main/resource-applier/resource-applier.ts`,
`main/routes/resource-applier/*.ts`, `main/router/route.ts:101-139`,
`main/router/router-content-types.ts`, `create-handler-for-route.injectable.ts:72-79`,
`common/fs/main/exec-file.injectable.ts`, `node_modules/.pnpm/tempy@3.2.0`):

- kubectl runs with the version-matched path (R6), `--kubeconfig <proxy
  kubeconfig> --cache-dir <cache>` and the environment `{...process.env,
  KUBECACHEDIR: <cache>, FREELENS_PROXY_TOKEN}`; Node's `execFile` with no
  option but `env`, so a 1 MiB limit on each output and no timeout; nothing
  kills it on a disconnect. Verified by running Node 24.22.1's `execFile`:
  more than 1 MiB on stdout fails with `stdout maxBuffer length exceeded`, a
  command that exits with an empty stderr with `Command failed: /bin/sh -c
  exit 3\n`, and a missing file with `spawn <file> ENOENT`.
- Create: `yaml.load` of the manifest (one document, else it throws),
  `status`, `metadata.resourceVersion` and the last-applied annotation
  removed, `yaml.dump`; written as `resource.yaml` (`0600`) in a fresh
  directory under the system temporary directory, removed afterwards;
  `kubectl apply --kubeconfig … --cache-dir … -o json -f <file>`. Answer
  `{callWasSuccessful: true, response: <stdout>}` or `{callWasSuccessful:
  false, error: <stderr or message>}`.
- Patch: `kubectl --kubeconfig … --cache-dir … patch <kind> <name>
  [--namespace <ns>] --type json --patch <json> -o json`; stdout, or a throw
  of stderr or message.
- Apply-all and delete-all: each manifest as `<index>.yaml` in a fresh
  directory, `kubectl <apply|delete> --kubeconfig … --cache-dir … <extra> -f
  <dir>`, the extra arguments `-o json` when apply gets none; on failure, the
  text after the first `.yaml": ` of stderr, else the message. An unknown
  cluster: `No cluster found for clusterId="<id>"`.
- The routes: the cluster from the host (no cluster: `400` `Cluster
  missing`); the body parsed as JSON; POST takes a string (Joi), PATCH
  `{name, kind, ns?, patch: [{op, …}]}`; a Joi failure is `400` with the
  `ValidationError` as JSON (`_original` and `details`); POST answers `200`
  `application/json` with the result above; PATCH `200` `application/json`
  with kubectl's stdout as it is, or `500` `text/plain` with the thrown text;
  a throw in create, such as a YAML error, is `500` `text/plain` with its
  text. A body that is not JSON fails Subtext's parse in `Router.getRequest`
  (`@hapi/subtext@8.1.5` `lib/index.js:204`,
  `Boom.badRequest('Invalid request payload JSON format')`); the error leaves
  `router.route`, and `main/freelens-proxy/freelens-proxy.ts:566-568` answers
  `500` `Oops, something went wrong.\n<error>`, for both routes: Verified by
  the `answers` mode of R13, which got `Oops, something went wrong.\nError:
  Invalid request payload JSON format`. The same run got, byte for byte, the
  Joi bodies the core's tests assert, `200` with `callWasSuccessful: false`
  for a manifest kubectl refuses, and `500` `text/plain` with kubectl's
  stderr for a patch of a missing resource. Its manifest files are under the
  real path of the temporary directory (`/private/var/…`), as tempy resolves
  it, which the core takes too.

**Decision**: `kube_tools/applier.rs` ports each with the same arguments,
files, modes, answers and statuses. Its kubectl runs with tokio's `Command`,
the environment of FR-006: the shell sync's (`Clusters::shell()`), plus
`KUBECACHEDIR` and the secret; the output limit is 1 MiB, as Node's, failing
with Node's text; the error message when stderr is empty is Node's `Command
failed: <file> <args…>\n` form, both as Node writes them (Finding above). The
YAML is read and written as a generic value with the core's YAML crate; a
manifest that is not one document (empty, `null`, invalid or several) gets
`500` with the core's own text (FR-001), while a scalar or a list goes to
kubectl, as js-yaml loads it and the Electron build passes it on. The Joi
`400` bodies are reproduced for the rules each route has, with Joi's messages
for those rules (`"value" must be a string`, `"name" is required`, …), checked
against the Electron build in quickstart section 2; no view sends PATCH, and
the dock never sends a non-string.

## R9. The kube tools

**Finding** (Verified, `main/kube-tools/kube-tools.ts:82-136`,
`resolve-kube-tools.injectable.ts`, `main/utils/clear-kube-env-vars.ts:7-19`,
`main/helm/helm-binary-path.injectable.ts:23`): without a cluster, the
`kubectlBinariesPath` setting when downloading is off, else the bundled
kubectl, and `helmBinariesPath` or the bundled helm; `PATH` gets nothing in
front and the bundled directory last. For a cluster, the kubectl of R6, the
directory of the version-matched kubectl in front when it is the one in use,
the bundled directory last. The environment: a copy of the base; for a
cluster, every key matching `/^kubeconfig$/i` removed; `PATH` rebuilt once,
without empty entries; `DEBUG` removed; for a cluster `KUBECONFIG`,
`KUBECACHEDIR` and `FREELENS_PROXY_TOKEN`; `HTTPS_PROXY` when a proxy is set;
`NO_PROXY` `localhost,127.0.0.1` before the old value.

**Decision**: `kube_tools/env.rs` ports them for macOS (no `Path` spelling)
as functions over a base environment the caller gives, with
`KubeTools::for_cluster` and `KubeTools::without_cluster`. Spec 005 is their
first caller; until then their tests are their callers.

## R10. Routes and channels

**Decision**: `kube_tools/applier.rs` adds `POST /api/stack` and
`PATCH /api/stack` for `Audience::Clusters`, the cluster from the view, and
answers `kubectl-apply-all` and `kubectl-delete-all` with `Channels::answer`;
a cluster frame that names another cluster is refused and logged, as
`own()` of `cluster/channels.rs` refuses it. The routes join routes.md of spec
004, and the two rows of the channel list say the core answers them.

## R11. The Tauri build's own frame page

**Decision** (FR-024): the frame page gains a Create panel once the cluster is
ready: a text area and a Create button. It splits the text at document
separator lines, skips documents that hold only blanks and comments, and
sends one `POST /api/stack` per document, as the dock sends one per object;
it shows `<kind> <name> successfully created.` for each success, from the
answer's JSON, and the error text otherwise, as the dock's notifications do.
The dock parses and dumps each object in the page; here the core does both,
so a document that is not an object gets the core's error rather than the
page's. `--scenario=apply` makes the page apply two ConfigMaps once the
sidebar shows, posting marks before each request and at each answer (R13).

## R12. The log

**Decision**: the core logs what the Electron build logs, with its prefixes
(`[KUBECTL]`, `[RESOURCE-APPLIER]`, `[KUBECONFIG-MANAGER]`), kubectl's
arguments included, since they hold neither the secret nor a credential, and
the path of a proxy kubeconfig, never its content. The listener logs its port
once and each refusal of R2 with its reason, never a request's
`Authorization`, under `[KUBE-TOOLS]`, a prefix of the core's own, since
freelens-proxy's lines are about its other duties.

## R13. Measuring

**Decision**: `specs/010-main-kube-tools/measure-kube-tools.mjs`, on the kind
cluster, each build in a data directory of its own that syncs only the kind
kubeconfig:

- **`apply`** (SC-002): five runs per build. Each starts the build, connects
  the cluster, and sends from the cluster frame the request the dock sends,
  `POST /api/stack` with one ConfigMap, twice, with names unique to the run
  and a label for cleanup. The Tauri page does it under `--scenario=apply`;
  in the Electron build the script evaluates the same `fetch` in the cluster
  frame through CDP, after recording the mark. The object's existence is the
  arrival of its `ADDED` event at a `kubectl get --watch` that the script
  starts beforehand with the kind kubeconfig; each time is from the mark
  before the request to that arrival, both read as the wall clock on the same
  machine. The answer's arrival is recorded too.
- **`answers`** (SC-001): the manifests of SC-001 and the channels and route
  of SC-003 of the spec through each build, the answers and the objects
  afterwards compared, the paths of the application masked.
- **`download`** (SC-004): a cluster of Kubernetes 1.36 (kind's node image
  for 1.36, Unverified to exist for kind v0.33.0; else the fake API server of
  the cargo tests answering `/version` with 1.36.0) connected in each build in
  turn, sharing one download directory setting; the kubectl run, the files of
  the directory, and the download count read from the logs.
- **`ports`** (SC-009): `lsof` of the core during spec 009's `lists` scenario,
  then after one apply.
- **`secrets`** (SC-007): the kubeconfigs of spec 009's `messages` mode, with
  tokens, keys and a plugin; after an apply through each, the data directory,
  the temporary directory and the log are searched for the placeholder
  credentials and the secret.

The figures go into `specs/baseline.md`.

The hand steps of quickstart sections 2 and 5 on the Create panel gave the
same results on both builds: several ConfigMaps `created`, then `configured`;
a YAML error shown; nothing sent for an empty text or one of comments only;
typed text kept while the kind container was stopped for longer than the 30 s
status check and started again. The control was the Electron build of this
branch, whose sources differ from `main` by one test file only.

## R14. Proving parity

**Decision**: cargo tests run the access, the proxy kubeconfig, the applier and
the preparation against the fake API server of spec 009, a fake mirror over
HTTP and TLS made in the test, and a fake kubectl, a shell script that records
its arguments and environment and prints what a case asks; the access tests
also run the bundled kubectl when it is present. The `answers` mode of R13
compares both builds end to end on the kind cluster. No test of the Electron
build is added: the behaviour to match is in its existing tests, which R15
ports, and the end-to-end comparison.

## R15. The existing tests of the area

**Decision**: each test maps to core tests that check the same behaviour:

| Electron test                                                            | Behaviour                                                                                                                                             | Core test                            |
| ------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------ |
| `main/kubectl/kubectl.test.ts`, `downloadKubectl`                        | the pin, the executable bit, a mismatch leaves nothing and keeps an existing binary, no pin no download, progress, phase, stall                       | `tests/kube_tools.rs`                |
| `main/kubectl/kubectl.test.ts`, `ensureKubectl`                          | refusals without a pin, the version directory still made, each problem once, the shared preparation, the other process's lock, the verification phase | `tests/kube_tools.rs`                |
| `main/kubectl/kubectl.test.ts`, `getPath`                                | downloading off, an unusable bundle (bare name or rejection), download and fallback with their reports                                                | `tests/kube_tools.rs`                |
| `main/resource-applier/resource-applier.test.ts`                         | patch and apply with the proxy kubeconfig and its cache directory, no separate preparation                                                            | `src/kube_tools/applier.rs`          |
| `main/kube-tools/kube-tools.test.ts`                                     | no empty `PATH` entry, the cluster's variables, no token without a cluster, the child's `PATH`, the base left unchanged                               | `src/kube_tools/env.rs`              |
| `main/__test__/kubeconfig-manager.test.ts`                               | the file and cache directory, written once and again when gone, `clear` best effort and repeatable                                                    | `src/kube_tools/proxy_kubeconfig.rs` |
| `main/freelens-proxy/with-freelens-proxy-credential-env.test.ts`         | the token in the environment, `PATH` untouched outside Windows, the base left unchanged                                                               | `src/kube_tools/env.rs`              |
| `main/freelens-proxy/freelens-proxy-token.test.ts`                       | the comparison: same, different, other length, empty or missing                                                                                       | `src/kube_tools/access.rs`           |
| `main/freelens-proxy/get-cluster-for-request.test.ts`, the loopback case | the cluster from the path, the path pointed at the API                                                                                                | `src/kube_tools/access.rs`           |
| `main/freelens-proxy/allowed-request.test.ts`                            | the host and the origin                                                                                                                               | `src/kube_tools/access.rs`           |
| `main/freelens-proxy/freelens-proxy.test.ts`, the token cases            | `403` without or with a wrong token                                                                                                                   | `tests/kube_tools.rs`                |
| `main/fetch/download-binary.test.ts`, progress, mid-body failure, stall  | the progress up to the total, a stream error as a failure, the stall abort and a slow download that keeps going                                       | `src/foundation/download.rs`         |

Left out: the init scripts of `kubectl.test.ts` (spec 005); the cases of
`kubeconfig-manager.test.ts` that start freelens-k8s-proxy (`ensureServer`),
whose counterpart is that writing the file opens the listener; the Windows
cases (`Path`, rename retries, `.exe`); the renderer-name cases of
`allowed-request.test.ts`; the size limit of `download-binary.test.ts`, which
kubectl does not use.

## R16. What this feature does not port

- The upgrade requests of a tool (exec, attach, port-forward), the shell
  tokens and the cookie token of freelens-proxy: spec 005 and
  main-port-forward.
- helm's routes and releases (main-helm), which will run helm with the proxy
  kubeconfig and environment of this feature.
- The init scripts of a cluster terminal (spec 005).
- `kube-tools-for-extensions` and the app event bus (Principle VII).
- What the Electron build does only on Windows or Linux.
