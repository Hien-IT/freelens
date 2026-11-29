# Research: Terminal

Phase 0 of [plan.md](./plan.md). Each item states the decision, why, and what
was set aside. **Verified** marks a fact read in the code of this repository
or observed on the development machine during planning; anything else is a
decision of this plan. Paths under `packages/core/src` are written from there
(`main/…`, `renderer/…`, `common/…`); `core/` is
`freelens-tauri/src-tauri/`.

## R1. The pty: portable-pty

**Decision**: `portable-pty` 0.9.0 (MIT, from the wezterm repository) opens
each terminal's pty in the core. Per terminal: one blocking reader thread,
one writer thread fed by a channel, and the master kept for `resize`. A
shell is ended with `SIGHUP`, as node-pty's `kill()` does by default
(**Verified**, node-pty 1.2.0-beta.18 `unixTerminal.js:230`). At quit every
remaining shell gets `SIGTERM`, as the Electron build's
`clean-up-shell-sessions.injectable.ts` sends it with `process.kill(pid)`
(**Verified**), then `SIGHUP`. Either way, the shell's process group gets
`SIGKILL` if the shell still runs 1 s later (R12).

A spike outside the repository (**Verified**, 2026-11-29) opened
`/bin/zsh -l` in a pty of 30 rows and 80 columns with
`portable-pty` 0.9.0 on the toolchain of the core: `stty size` printed
`30 80`; after `resize` to 40 × 120 it printed `40 120`; one typed character
came back in 175 µs; `exit 7` gave exit code 7; `kill()` ended a child with
`SIGHUP`. It adds `nix` 0.28 with `cfg_aliases`, `filedescriptor` 0.8,
`serial2`, `shell-words`, `downcast-rs`, `shared_library` and, for Windows
only, `winreg` to `Cargo.lock` (**Verified**, `git diff Cargo.lock`);
`anyhow`, `libc`, `log`, `lazy_static`, `bitflags` and `winapi` are already
there.

The spawn copies node-pty's: `TERM` is set to `xterm-256color`, the name the
Electron build passes, because node-pty sets `env.TERM = name`
(**Verified**, `unixTerminal.js:63-64`); the size is 80 columns and 30 rows
until the view gives its own (`main/shell-session/shell-session.ts:212-224`).

**Rationale**: The runbook names it, it is the pty layer of a terminal that
ships on macOS, and the spike shows every operation the feature needs. A
blocking reader thread is what the crate offers; one thread per terminal is
cheap against the five terminals of the checks.

**Alternatives considered**: `pty-process` or raw `openpty` with `libc`
(more code of our own for the same result); a tokio `AsyncFd` reader
(portable-pty exposes a blocking `Read`; wrapping its fd bypasses the crate).

## R2. The data path over the channels of spec 002

**Decision**: A terminal's data travels on four channels of spec 002, whose
payloads carry the Electron build's own terminal messages
(`common/terminal/channels.ts`, **Verified**) with the terminal's tab id,
so that the renderer's dock can later move from its WebSocket to them by
changing its transport only:

| Channel                   | Kind | Dir | Value                                                          | Takes the place of in the Electron build   |
| ------------------------- | ---- | --- | -------------------------------------------------------------- | ------------------------------------------ |
| `terminal:open`           | req  | v→m | `{ id, type?, node?, shellToken }` → `null`                    | the WebSocket upgrade to `/api?…`          |
| `terminal:client-message` | msg  | v→m | `{ id, message }`, `message` a `TerminalClientMessage`         | a frame the view sends on the socket       |
| `terminal:close`          | msg  | v→m | `{ id }`                                                       | the view closing the socket with code 1000 |
| `terminal:server-message` | msg  | m→v | `{ id, type, … }`: `stdout` with `text`, `status`, `connected` | a frame main sends on the socket           |

- `id`, `type` (`"node"` or `"standalone"`, absent for a cluster terminal),
  `node` and `shellToken` are the query parameters of the Electron build's
  socket (`main/freelens-proxy/proxy-functions/shell-api-request.injectable.ts:28-32`,
  **Verified**). The cluster is the sending view's, as Electron takes it from
  the host (**Verified**, `get-cluster-for-request.injectable.ts`).
- `terminal:server-message` is sent with `send_to` to the view the terminal
  belongs to, and to no other. `stdout` carries its output in `text`, the
  field `send_appending_to` appends to (R3).
- A refused open answers the error `Invalid shell request`, the text the
  Electron build writes to the socket (**Verified**,
  `shell-api-request.injectable.ts:40-42`).
- Messages from one view arrive in order (**Verified**, spec 002: one batch
  in flight, listeners called in order); core→view messages carry a growing
  `seq` per queue.

The Electron build's socket close codes map onto the channels:

| Electron build                                    | Tauri build                                  | The shell                                  |
| ------------------------------------------------- | -------------------------------------------- | ------------------------------------------ |
| the view closes with 1000 (the tab closes)        | `terminal:close`                             | ended (SIGHUP)                             |
| 1001 or 1006 (the view goes away or reloads)      | the view's queue restarts, closes or reopens | kept                                       |
| a socket closes while its cluster is disconnected | the cluster disconnects (R12)                | ended                                      |
| a new socket for a running pty                    | `terminal:open` for a running terminal       | resumed: `connected`, then the last output |

**Rationale**: The plan's input names the channels. Messages of the same
shape keep the Electron build's protocol in one place for both builds, and
the channels already carry the view that sent a request, which the tokens
of R5 need.

**Alternatives considered**: A WebSocket on a loopback listener, as spec
010's access listener serves tools (not the channels the input names, and a
page of the custom scheme would need a mixed-content exception); one channel
per terminal (`terminal:<id>`), as `command-palette:<clusterId>:open` is
named at run time (more listeners for the view to manage, same guarantees).

## R3. Output: coalesced, ordered, bounded

**Decision**:

- **Coalesced**: the core reads up to 64 KiB from the pty at a time, decodes
  it as UTF-8, and sends it with `send_appending_to(view, channel, key, …)`,
  `key` being `terminal:<scope>:<id>`, so that the output a view has not yet
  polled waits as one message whose `text` grows (**Verified**,
  `core/src/messaging/queues.rs:321-351`). A flood therefore never fills a
  queue with messages: the queue closes past 10 000 messages
  (**Verified**, `MESSAGE_LIMIT`, `queues.rs:21-25`).
- **Ordered**: `push_appending` appends to the waiting message even when
  other messages were queued after it (**Verified**). A `status` or
  `connected` message of a terminal is therefore sent with a new
  `Sender::send_after(view, channel, key, …)`, which ends the key's waiting
  message before it appends, so the next output starts a new message after
  it.
- **Bounded, with flow control**: a new `Sender::appending_len(view, key)`
  gives the size of the key's waiting `text`. While it is over 1 MiB the
  reader stops reading the pty, checking again every 20 ms, so the program
  blocks on its writes, as it would on a slow terminal, and nothing is lost
  while the view reads. What the core holds for a view that does not read is
  that 1 MiB per terminal, plus the pty's own buffer.
- **UTF-8**: bytes that end inside a character are kept for the next read
  (at most 3), so a character split across reads is sent whole; invalid bytes
  become U+FFFD, as node-pty's UTF-8 decoding gives them.
- **Last output**: the text of the last read is kept per terminal, as the
  Electron build keeps its last `onData` chunk
  (**Verified**, `shell-session.ts:184`, `lastOutputs`). It is sent after
  `connected` on a resume, and to a view whose queue reopens (spec 002's
  `QueueEvent::Reopened`), whose waiting output was dropped when it closed.

**Rationale**: FR-014 asks for order, no loss while the view reads, and a
bound when it does not; the appending message, the ordering rule and the
pause give all three with two small additions to `Sender`. The 1 MiB bound
is far above what a view that reads normally lets wait, and below what makes
a reload slow.

**Alternatives considered**: One message per read with `send_to` (10 MB of
output in 8 KiB reads is 1 280 messages, and a stalled view closes its queue
at 10 000); dropping the oldest text past the bound (loses output while a
slow view still reads, against FR-014); a ring buffer of scrollback for the
replay (the Electron build replays one chunk; xterm keeps the scrollback in
the view).

## R4. Input and size

**Decision**: `terminal:client-message` with `{type:"stdin", data}` writes
`data` to the pty, `{type:"resize", data:{width, height}}` resizes it to
`width` columns and `height` rows, and `{type:"ping"}` is ignored, as in
the Electron build (**Verified**, `shell-session.ts:355-386`). The listener
only hands the message to the terminal's writer thread through a channel, so
a pty that is not read does not block the messaging route. Messages for a
terminal that is not running, or from a view that does not own it, are
dropped.

**Rationale**: The listener runs on the route's task; a blocking write there
would stall every later message of the view.

## R5. The tokens

**Decision**: `cluster:shell-api` takes `[clusterId, tabId]` and
`app:standalone-shell-api` takes `tabId`; each answers a fresh token, 128
random bytes as standard base64 (172 characters), as the Electron build
mints 128 bytes (**Verified**,
`shell-request-authenticator.ts:29-36`). The core keeps, per scope
(`@standalone` or the cluster id) and tab, the last token minted with the
view it was handed to and when; minting again for the same tab replaces it,
as in the Electron build.

- A cluster's token is handed only to that cluster's frame
  (`View::Cluster(id)` with `id == clusterId`), the standalone token only to
  `View::Main`; any other request is refused with
  `<channel> is answered only for the sending view's own terminals`.
- `terminal:open` accepts a token only from the view it was handed to, for
  the scope of that view and the tab it names, once: it is removed when it
  is checked, whether it matches or not, and compared in constant time.
- A token not spent within 5 minutes is dropped, and the core keeps at most
  256; past that the oldest is dropped. Nothing logs a token.

**Rationale**: FR-016 and FR-018. The renderer asks for a fresh token at
every connect and reconnect (**Verified**, `renderer/api/terminal-api.ts:85-124`),
so a short life costs nothing.

**Alternatives considered**: Tokens without expiry, as in the Electron build
(FR-018 asks for a bound); a token bound to the cluster only, as in the
Electron build (the clarification of the spec ties it to the view).

## R6. The token's type in the Electron build (FR-017)

**Decision**: Both token channels carry the token as a base64 `string` in
both builds. In the Electron build:

- `common/ipc/shell-token-channels.ts` types both channels with `string`;
- the two listeners of `main/freelens-proxy/proxy-functions/shell-request-authenticator/`
  answer `Buffer.from(token).toString("base64")`; `authenticate` already
  decodes the base64 of the socket's query;
- the renderer's `request-cluster-shell-token.injectable.ts` and
  `request-standalone-shell-token.injectable.ts` decode the answer back into
  a `Uint8Array`, so `TerminalApi` and its `RequestShellToken` keep their
  type.

`TerminalApi`, its dependencies and `RequestShellToken` are part of the
published extension API (**Verified**,
`packages/extensions/dist/extension-api.d.ts`, `type RequestShellToken =
(tabId: string) => Promise<Uint8Array>`), and the token channels are not
(**Verified**, no reference under `extensions/`). Changing the channels and
keeping the requesters' return type leaves the API unchanged (Principle III,
FR-020). The tests of the token, the requesters and the socket move to a
string on the channel and keep every assertion.

**Rationale**: The Tauri transport rejects typed arrays (**Verified**,
`messaging-for-tauri/src/wire.ts`), so the channel's type has to change in
both builds; the API does not.

**Alternatives considered**: Changing `RequestShellToken` to a string (a
breaking change of the extension API for a transport detail); a separate
channel for the Tauri build (two contracts for one request).

## R7. The shell, its arguments and its directory

**Decision**: The rules of `main/shell-session/local-shell-session/local-shell-session.ts`
and `shell-session.ts` for macOS (**Verified**):

- the shell is `terminal_shell(&preferences)` of spec 011, read at each
  open; its name is its base name in lower case;
- a cluster terminal: `bash` gets `--init-file <dir>/.bash_set_path`, or
  `--norc` when the init scripts could not be written; `fish` gets
  `--login --init-command 'export PATH=…; export KUBECONFIG=…; export KUBECACHEDIR=…'`;
  `zsh` gets `--login`; any other shell nothing;
- a standalone terminal: `bash`, `fish` and `zsh` get `--login`, any other
  nothing;
- the working directory is the first of these that is an existing directory:
  the cluster's `terminalCWD` preference (cluster terminals only), `HOME`,
  the account's home directory, `/Users`, else `.`;
- a shell the system cannot start fails the open with the status
  `Failed to open the shell session: <error>`, as the Electron build reports
  it (**Verified**, `shell-api-request.injectable.ts:53-60`), and no other
  terminal is touched.

**Rationale**: FR-006. What the Electron build does on Windows (PowerShell,
`PATHEXT`, `WSLENV`, `LENS_SESSION`) has no counterpart on macOS.

## R8. The environment

**Decision**: As the Electron build composes it (**Verified**, the order of
`shell-session.ts:435-510` and `local-shell-session.ts:58-70`):

1. **The base** is `ShellEnv::login_environment(shell)` of spec 011, cached
   per `<clusterId|standalone>:<shell>` as `shell-envs.injectable.ts` caches
   it: a terminal whose key is cached starts with it at once and refreshes it
   in the background; one whose key is not shows
   `Resolving shell environment ...` and waits. When the read fails, the
   terminal shows its reason as an error status and starts with the shell
   sync's environment.
2. **The kube tools** of spec 010: `KubeTools::for_cluster(id, &progress)`
   or `without_cluster()`, composed by `KubeTools::environment` with the
   cluster's proxy kubeconfig and its `httpsProxy` preference, or with the
   application's `httpsProxy` for a standalone terminal.
3. **The terminal's own variables**: `PTYSHELL` = the shell, `PTYPID` = the
   core's process id (the Electron build gives its main process's),
   `TERM_PROGRAM` = `Freelens`, the Electron build's application name, and
   `TERM_PROGRAM_VERSION` = the Tauri build's version, `TERM=xterm-256color`.
4. **zsh of a cluster terminal**: `OLD_ZDOTDIR` = `ZDOTDIR` of the base, else
   its `HOME`; `ZDOTDIR` = the init scripts' directory;
   `DISABLE_AUTO_UPDATE=true`.

No extension modifies it: the Tauri build has none (spec Assumptions).

**Rationale**: FR-007 and FR-008. Every piece but the cache and the terminal
variables already exists in the core.

## R9. The init scripts of a cluster terminal

**Decision**: A port of `writeInitScripts` of `main/kubectl/kubectl.ts:713-799`
(**Verified**): `.bash_set_path` and `.zlogin`, mode 0644, starting with
`# freelens-initscript v4`, written into the directory of the cluster's
kubectl version under the download directory, where the Electron build
writes them, and written again at every cluster terminal's open, as the
Electron build writes them, since they carry the kube tools' directories
(**Verified**, `writeInitScripts` writes both files each time). They rebuild
`PATH` as the kube tools' prefix, the user's entries without repeats and the
suffix, restore `KUBECONFIG` and `KUBECACHEDIR` after the user's startup
files, and put `localhost,127.0.0.1` in front of `NO_PROXY`. A failure to
write them shows
`Failed to write the shell init scripts for kubectl v<v> (<error>) - starting the shell without them`
and starts bash with `--norc` and zsh without `ZDOTDIR`.

**Rationale**: Spec 010 left the init scripts to this feature (its
Assumptions). Both builds sharing the directory and the header means either
build reads the other's scripts.

## R10. The status lines

**Decision**: `terminal:server-message` with
`{type:"status", data:{message, level}}`, sent with `send_after` (R3), with
the Electron build's texts and order (**Verified**,
`main/shell-session/send-terminal-status.ts` and its test):

- a cluster terminal: `Starting cluster proxy ...`, `Checking kubectl v<v> ...`,
  `Resolving shell environment ...` (when not cached), `Starting shell ...`;
- a node terminal adds `Creating node shell pod ...` and
  `Waiting for the node shell pod ...`;
- a standalone terminal: `Resolving shell environment ...` (when not cached),
  `Starting shell ...`;
- the kubectl preparation of spec 010 through `Progress`: its phases as info,
  `Downloading kubectl v<v>  <pct>%  <bytes> / <total>` at most every 200 ms,
  its problems as errors;
- every line on one line, cut to 500 characters with `...`.

A shell that exits sends `stdout` `"\n\x1b[0m\x1b[1m[Process exited with code N]"`
and is forgotten (**Verified**, `shell-session.ts:335-351`).

## R11. The node terminal

**Decision**: As `main/shell-session/node-shell-session/node-shell-session.ts`
(**Verified**), through the core's client of spec 009 (`Clusters::client`):

- the pod `node-shell-<uuid v4>` in `kube-system`, with the spec of
  `node-shell-session.ts:223-258` and, by the node's
  `status.nodeInfo`: Linux (or unknown, with a warning in the log) the
  cluster's `nodeShellImage` or `docker.io/library/alpine`, privileged,
  `nsenter -t 1 -m -u -i -n -p --` and either
  `apiclient exec admin bash -l` (an `osImage` starting `Bottlerocket OS`)
  or `sh -c "command -v bash >/dev/null && exec bash -l || exec sh -l"`;
  Windows `mcr.microsoft.com/powershell` as a host process; pull secrets
  from `imagePullSecret`;
- a watch of the pod until `Running`; `Failed` gives its message or
  `<reason> (exit code N)`; 2 minutes give `Pod creation timed out`; the
  terminal closing ends the wait; an error shows
  `Error occurred: <message>`;
- the attach runs the cluster's kubectl
  `--cache-dir <cache> attach -q -i -t -n kube-system <pod>` in the pty, with
  the proxy kubeconfig and the environment of spec 010, as a cluster's tool
  runs; `--cache-dir` as the Electron build passes it
  (`node-shell-session.ts`, **Verified**);
- the pod is deleted when the terminal closes, whatever closed it, once its
  creation has settled, and when the open fails.

A node terminal whose view reloads keeps its pty and its pod; the Electron
build deletes the pod on any socket close (an [Inference] of the research
agent: its resumed pty then attaches to a pod that is gone). The core keeps
both, so a reload resumes a working shell; FR-012 asks for that.

**Rationale**: FR-010. Attaching through kubectl reuses the access of spec
010 rather than adding a WebSocket client to the core (`kube` has no `ws`
feature enabled, **Verified**).

**Found while implementing**: the access of spec 010 refused every upgrade
with `400` (its contracts/access.md, its research R16 leaving them to this
feature), and `kubectl attach` is one, so the first node terminal on the kind
cluster ran but never attached. The access now passes an upgrade through as
the Electron build's proxy does: the request with the context's credentials
and its `Upgrade`, then on `101` the tool's connection joined to the API
server's until either ends or the cluster disconnects
(`core/src/kube_tools/access.rs` `upgrade`; tests
`an_upgrade_reaches_the_api_server_with_the_context_s_credentials_and_joins_the_connections`
and `an_upgrade_the_api_server_refuses_gets_its_answer`). The same pass gives
a cluster terminal's own `kubectl exec`, `attach` and `port-forward`, as the
Electron build's terminal has them.

**Alternatives considered**: `kube`'s `AttachParams` (adds `ws` and
tungstenite to the core for one use).

## R12. The terminal's life

**Decision**: A `Terminals` handle keeps the running terminals by
`(scope, tab id)`, with the view that owns each.

- `terminal:close` from the owner ends the shell (`SIGHUP`, and `SIGKILL` to
  its process group if it still runs 1 s later, below), deletes a node
  terminal's pod, and forgets the terminal.
- A shell that exits is reported (R10) and forgotten.
- A view whose queue restarts or closes keeps its terminals running; a
  `terminal:open` with a new token resumes one. A queue that reopens gets
  `connected` and the last output of each of its terminals (R3).
- A cluster that disconnects or is removed ends its terminals: `Clusters`
  gains `on_disconnected(Fn(&str))`, called from `ClusterBackend::disconnected`
  (`core/src/cluster/mod.rs:516-531`), which has no public listener today
  (**Verified**). The Electron build ends them when their frame's sockets
  close while the cluster is disconnected; the Tauri build's frame need not
  close for it.
- A view that stops polling keeps its terminals: after 60 s its queue closes
  and the frame record forgets a cluster's frame, which ends only that view's
  watches (**Verified**, `core/src/cluster/watch.rs:232-235`) and does not
  disconnect the cluster, so no shell ends with it (SC-007).
- At quit, `RunEvent::Exit` calls `Terminals::stop_all()` beside
  `disconnect_all` and `ShellEnv::stop` (`core/src/lib.rs:417-428`), which
  ends every shell as below and deletes the node terminals' pods.

**Rationale**: FR-011 to FR-013.

**The shells at quit.** The Electron build's quit sends each shell `SIGTERM`
(`process.kill(pid)` in `clean-up-shell-sessions.injectable.ts`) and then
ends its process, which closes every pty and so sends `SIGHUP` to each shell,
the pty's controlling process. `stop_all` gets no such hangup: the core's
reader thread holds a copy of the pty's master until the shell's side closes,
so the pty stays open while the shell runs, and the core runs on after
`stop_all`, as the tests do.

`SIGTERM` alone left shells running (**Verified**:
`stop_all_leaves_no_shell_running` failed 10 runs of 10). An interactive
shell ignores `SIGTERM`. The test types `printf 'P%sQ\n' $$; exec sleep 300`
and stops once the pid is printed; at that moment the last of its three
shells was still `/bin/bash`, between its `printf` and its `exec`
(`proc_pidpath`), and 1.5 s later its pid was `sleep 300`. With 500 ms
between the printed pid and `stop_all`, the test passed. What the child
inherits plays no part: portable-pty resets `SIGHUP`, `SIGTERM` and the other
dispositions to their defaults, clears the signal mask and calls `setsid`
before it runs the shell (`src/unix.rs` of portable-pty 0.9.0).

`SIGHUP` after the `SIGTERM` was not enough either (**Verified**: 8 runs of
10 failed the same way). bash 3.2, the `/bin/sh` of macOS, took both signals
in that window, did not end, and ran its `exec`: 1.5 s later its pid was
`sleep 300`, with no signal pending or blocked. That a shell which catches a
signal acts on it only at its next check, and that an `exec` before the check
discards it with the shell's image, is **Unverified**; what holds either way
is that no signal a shell may catch closes the window.

**Decision**: `Session::stop` sends the shell `SIGTERM` and then `SIGHUP`,
the two signals the Electron build's quit gives it, so that a shell at its
prompt, and a program that handles them, ends as it does there. `stop_all`
then waits at most 1 s (`session::GRACE`) for the shells to be reaped, and
sends `SIGKILL` to the process group of each one still running: the shell
leads its group because of `setsid`, whatever it has become through `exec`.
The wait runs within the 2 s the quit already gives the pods' deletion, and
ends before the process does. No signal goes to a shell that has been reaped,
whose pid may then be another process's.
`stop_all_kills_what_ignores_its_signals` runs
`trap '' TERM HUP; exec sleep 300`, which only the `SIGKILL` ends.

**Closes.** A close, and a cluster's disconnect, end a terminal with
`SIGHUP`, as node-pty's `kill()` does, and the same window applies: a close
sent right after the printed pid left `sleep 300` running in 9 runs of 10
(**Verified**). `Session::kill` therefore also sends `SIGKILL` to the shell's
process group if the shell is not reaped 1 s later, from a thread of its own,
so that the close does not wait for it.
`a_close_leaves_nothing_of_its_terminal_running` closes one terminal in that
window and one that ran `trap '' HUP; exec sleep 300`.

Neither kills a job that an interactive shell runs in a process group of its
own: it gets the `SIGHUP` the shell passes on to its jobs as it ends
(bash(1), "SIGNALS"), and one that ignores `SIGHUP` outlives its terminal, as
it does in any terminal.

## R13. The docks of the Tauri build's pages

**Decision**: `freelens-tauri/ui/src/renderer/terminal/` holds a dock used by
both pages: the catalog page runs the standalone dock, the frame page of a
cluster the dock of that cluster's terminals and of node terminals, opened
from a list of the cluster's nodes read through `/api-kube`.

- `@xterm/xterm` 6.0.0 with its repository patch, `@xterm/addon-fit` 0.11.0
  and `@xterm/addon-web-links` 0.12.0, from the pnpm catalog (**Verified**,
  `pnpm-workspace.yaml:91-93, 240`), as dependencies of
  `freelens-tauri/package.json`; options `cursorBlink: true`,
  `cursorStyle: "bar"`, the user's `fontFamily` and `fontSize`
  (`renderer/components/dock/terminal/terminal.ts:99-104`, **Verified**).
- The settings come from the user store through the store channels the core
  answers since spec 007 (**Verified**, channel list:
  `persistent-storage-initial-values` for the model of `lens-user-store` at
  load, `store-sync-renderer:<conf path>` for its changes), which the pages
  do not use yet: `terminalConfig` (default font size 12, family
  `RobotoMono`) and `terminalCopyOnSelect`, followed while the page is open. The fonts are the
  renderer's own files (`features/terminal/renderer/fonts/*.ttf`), loaded with
  `FontFace` from the page's assets.
- The macOS key mappings of `renderer/components/dock/terminal/terminal-key-mapping.ts`
  (7 entries, **Verified**), Cmd+K clearing, Ctrl+C with a selection not
  sent, as the renderer's terminal does.
- The size is fitted on open, on a resize of the dock (a `ResizeObserver`)
  and of the window (debounced 250 ms), and sent with `resize` only when it
  changed.
- Status lines are drawn as the renderer draws them (info gray on one line,
  error red ending a line); `Connecting ...` is shown before the open.
- Input before the terminal is ready is held and sent once, as the renderer's
  `pendingCommands` does; a reload reopens each tab with a fresh token.

**Rationale**: FR-001 to FR-005 and the clarification that the Tauri pages
run the dock until the renderer does.

## R14. The clipboard

**Decision**: The terminal copies and pastes with `navigator.clipboard`, as
the renderer's terminal does (**Verified**, `terminal.ts:214-240`):

- Cmd+C copies the selection and Cmd+V pastes with `xterm.paste`, handled by
  the terminal itself, since the Edit menu that the Electron build relies on
  is spec 006's (spec Assumptions);
- copy on select and paste on the secondary click when
  `terminalCopyOnSelect` is on;
- the cluster frame's iframe gets `allow="clipboard-read; clipboard-write"`,
  as the Electron build's frame has it (**Verified**,
  `specs/004-cluster-frames/research.md`), and no other permission.

The spike of T004 (**Verified**, 2026-11-29, the built core with both pages)
found both views secure contexts (`isSecureContext` true) with
`navigator.clipboard.writeText` and `readText` present. Whether WebKit then
grants them on a real click could not be shown: System Events refused the
scripted click (`-25208`), which [Inference] the session's lack of the
Accessibility permission explains. So the terminal calls `navigator.clipboard`
first and, when it rejects, asks the core through two request channels,
`terminal:clipboard-write` (`string` → `null`) and `terminal:clipboard-read`
(`null` → `string`), answered only for a view that owns a running terminal,
which the core serves with `/usr/bin/pbcopy` and `/usr/bin/pbpaste`. Both are
called only from the terminal's key and click handlers. The check in the
running application (quickstart section 4) shows which path a click takes.

**Rationale**: FR-004; the spec grants the clipboard only to the views that
show a terminal and only on the user's action, which `navigator.clipboard`
enforces itself.

## R15. Styles under the pages' policy

**Decision**: The content security policy of the main window and of the
cluster frames (`core/src/scheme.rs:23-25`) gains
`style-src 'self' 'unsafe-inline'`. xterm 6.0.0 creates `<style>` elements
for its theme and its sizes (**Verified**, three `createElement("style")` in
`lib/xterm.mjs`), which `default-src 'self'` blocks. Scripts, connections
and frames keep their rules. xterm's own stylesheet is imported by the page
and served from `/assets/`.

The spike of T004 (**Verified**) drew an 80-column xterm in the catalog page
and in a cluster frame under the new policy: rows 17 px high, the screen
720 px wide, its three style elements applied.

**Rationale**: Without it the terminal draws no cell at the right size.
Inline styles cannot run code; the scripts stay at `'self'`.

**Alternatives considered**: A nonce per page (xterm does not take one for
the style elements it makes); the WebGL renderer addon (another dependency,
and it still makes style elements).

## R16. Measuring

**Decision**: `specs/005-terminal-pty/measure-terminal.mjs` drives both
builds as the scripts of specs 010 and 011 do, on the kind cluster of
`specs/baseline.md`:

- **Electron build**: over CDP, in the cluster frame or the main window, it
  asks for a token with `ipcRenderer.invoke` and opens the Electron build's
  own socket to `/api`, so the dock's transport is measured, not its drawing.
- **Tauri build**: `--scenario=terminal` makes the pages open the same
  terminals through the channels and mark the times through `/api/mark`.
- **Environment (SC-001)**: both builds start with `FREELENS_MEASURE_DIR` in
  their environment, so that the same command,
  `env -0 > "$FREELENS_MEASURE_DIR/<build>-<kind>.env"; kubectl get ns …; helm list -A …`,
  writes the files the script compares.
- **Latency and throughput (SC-006)**: 200 typed characters, each timed to
  its echo; `head -c 10000000 /dev/urandom | base64` followed by a marker,
  timed to the marker.
- **The rest**: five terminals (SC-003), `stty size` after a resize
  (SC-004), a reload and two minutes without reading (SC-007), and the
  processes and pods left after a close, a disconnect and a quit (SC-008).

Every run uses data directories of its own whose user stores sync only the
kind kubeconfig, and `KUBECONFIG=""`.

## R17. The existing tests, and the tests of the core

**Decision**: The core's tests take over the cases of the Electron build's
tests that apply on macOS (**Verified**, file names from the research of the
main side):

| Electron test                                                      | Core test                                                                                                                  |
| ------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `main/shell-session/local-shell-session/technical.test.ts`, macOS  | `core/tests/terminal.rs`: args, `PATH`, init scripts, `--norc`, the shell read at each open, phases, a close at each stage |
| `main/shell-session/standalone-shell-session/technical.test.ts`    | `core/tests/terminal.rs`: no kubectl or proxy, two phases, `KUBECONFIG`, `HTTPS_PROXY`, the `PATH` suffix                  |
| `main/shell-session/node-shell-session/technical.test.ts`          | `core/tests/terminal.rs` with the fake API server: the pod, the attach arguments, the failed pod, a close at each stage    |
| `main/shell-session/session-identity.test.ts`                      | `core/tests/terminal.rs`: scopes apart, resume, output only to the new view, `connected` then the last output              |
| `main/shell-session/send-terminal-status.test.ts`                  | unit tests of `core/src/terminal/status.rs`                                                                                |
| `shell-request-authenticator.test.ts`, `shell-api-request.test.ts` | unit tests of `core/src/terminal/tokens.rs` and `core/tests/terminal.rs`                                                   |
| `start-main-application/runnables/clean-up-shell-sessions.test.ts` | `core/tests/terminal.rs`: no shell after `stop_all`                                                                        |

The Windows cases have no counterpart. The renderer's tests of the dock stay
the Electron build's; the Tauri pages' dock is checked in the running
application (quickstart section 4).

## R18. What does not change

- The Electron build changes only the type of the two token channels and
  their requesters and listeners (R6), with their tests.
- No Tauri command or capability is added; the pages reach the core only
  through the channels.
- The channel list's section "terminal-pty (005)" gains the four channels of
  R2 and the string type of the two token channels (FR-019).
