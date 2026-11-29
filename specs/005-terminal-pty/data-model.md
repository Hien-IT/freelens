# Data Model: Terminal

Phase 1 of [plan.md](./plan.md). Nothing here is written to disk but the init
scripts (R9); every other value lives in the core's memory while the
application runs.

## Terminal

One tab of a dock, kept by the core's `Terminals` while its shell runs.

| Field         | Type                              | Rule                                                                                           |
| ------------- | --------------------------------- | ---------------------------------------------------------------------------------------------- |
| `scope`       | `@standalone` or a cluster id     | the scope of the view that opened it: `View::Main` → `@standalone`, `View::Cluster(id)` → `id` |
| `id`          | string                            | the tab id the view gives; with `scope`, the terminal's key                                    |
| `kind`        | `cluster`, `node` or `standalone` | from `type` and `node` of `terminal:open` and the view (contracts/channels.md)                 |
| `node`        | string, optional                  | the node of a node terminal                                                                    |
| `owner`       | `View`                            | the view the token was handed to; the only view that gets its output and sends its input       |
| `shell`       | the pty child                     | ended by `SIGHUP` on close, `SIGTERM` and `SIGHUP` at quit; then `SIGKILL` (R12)               |
| `last_output` | string                            | the text of the last read, for a resume or a reopened queue (R3)                               |
| `pod`         | string, optional                  | the node terminal's pod in `kube-system`, deleted when the terminal ends                       |

Two terminals with the same `scope` and `id` cannot run at once: a
`terminal:open` for a running one resumes it.

### States

```text
opening ──► running ──► exited (reported, forgotten)
   │           │
   │           ├──► closed by terminal:close (SIGHUP, SIGKILL after 1 s, pod deleted, forgotten)
   │           ├──► ended by its cluster's disconnect (SIGHUP, SIGKILL after 1 s, pod deleted, forgotten)
   │           └──► ended at quit (SIGTERM, SIGHUP, SIGKILL after 1 s, pod deleted)
   └──► failed (status error, pod deleted, forgotten)
```

A view whose queue restarts, closes or reopens changes no state: the terminal
keeps running and keeps its owner.

## Shell token

| Field       | Type      | Rule                                                  |
| ----------- | --------- | ----------------------------------------------------- |
| `value`     | 128 bytes | random; handed out as standard base64, 172 characters |
| `scope`     | string    | `@standalone` or the cluster id the request named     |
| `id`        | string    | the tab id the request named                          |
| `view`      | `View`    | the view it was handed to                             |
| `minted_at` | instant   | dropped 5 minutes later if not spent                  |

At most one per `(scope, id)`, the last minted, and at most 256 in all; the
oldest goes first. Removed when checked, whether it matched or not. Never
logged.

## Environment cache entry

| Field  | Type               | Rule                                                             |
| ------ | ------------------ | ---------------------------------------------------------------- |
| key    | string             | `<clusterId or standalone>:<shell>`                              |
| `base` | `LoginEnvironment` | the last read of spec 011's `ShellEnv::login_environment(shell)` |

Read on first use and waited for; later uses take it at once and refresh it in
the background (R8).

## Terminal messages

As the Electron build's `common/terminal/channels.ts`, with the tab `id`:

| Direction | Payload                                                        | Effect                                                  |
| --------- | -------------------------------------------------------------- | ------------------------------------------------------- |
| v→m       | `{ id, message: { type: "stdin", data: string } }`             | `data` written to the pty                               |
| v→m       | `{ id, message: { type: "resize", data: { width, height } } }` | the pty resized to `width` columns and `height` rows    |
| v→m       | `{ id, message: { type: "ping" } }`                            | ignored                                                 |
| v→m       | `{ id }` on `terminal:close`                                   | the terminal ends                                       |
| m→v       | `{ id, type: "stdout", text: string }`                         | output; waiting `text` of one terminal is appended (R3) |
| m→v       | `{ id, type: "status", data: { message, level } }`             | a status line; `level` is `info` or `error`             |
| m→v       | `{ id, type: "connected" }`                                    | a resume; the last output follows as `stdout`           |

## Output in flight

Per terminal and view: the `text` of the one waiting `stdout` message, at most
1 MiB before the reader pauses (R3), and up to 3 bytes of an unfinished UTF-8
character kept for the next read.

## Node shell pod

The pod of contracts/node-shell.md: `node-shell-<uuid v4>` in `kube-system`,
owned by one node terminal, created before its pty and deleted when it ends.
