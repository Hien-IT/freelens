# Contract: The Channels of the Terminal

FR-014 to FR-019; research R2 to R6, R10 and R12. Answered by
`core/src/terminal/`.

## The token channels

| Channel                    | Kind | Dir | Request              | Answer   | Views                         |
| -------------------------- | ---- | --- | -------------------- | -------- | ----------------------------- |
| `cluster:shell-api`        | req  | v→m | `[clusterId, tabId]` | `string` | the frame of `clusterId` only |
| `app:standalone-shell-api` | req  | v→m | `tabId`              | `string` | the main window only          |

- The answer is a fresh token, 128 random bytes in standard base64. It
  replaces any earlier token of the same scope and tab.
- Any other view gets the error
  `<channel> is answered only for the sending view's own terminals`.
- The Electron build answers both with the same type, `string`, for every
  view (research R6).

## Opening

`terminal:open`, request, view → core:

```json
{ "id": "<tab id>", "type": "node", "node": "<node name>", "shellToken": "<token>" }
```

`type` is absent for a cluster terminal, `"node"` with `node` for a node
terminal, `"standalone"` for a standalone terminal; the Electron build's
socket query has the same names.

| The request                                                                                | The answer                            |
| ------------------------------------------------------------------------------------------ | ------------------------------------- |
| a token minted for this view, its scope and `id`, not spent, not expired                   | `null`; the terminal opens or resumes |
| a cluster terminal or node terminal from the main window, or a standalone one from a frame | the error `Invalid shell request`     |
| no token, a spent, expired or unknown one, one for another tab, scope or view              | the error `Invalid shell request`     |

The token is spent when it is checked, whether it matched or not.

- **A new terminal**: status lines (contracts/environment.md), then the
  shell's output as it comes.
- **A running terminal** of the same scope and `id`: `connected`, then the
  last output as one `stdout`; the view becomes its owner.
- **A shell that cannot start**: the status error
  `Failed to open the shell session: <error>`; the terminal is forgotten.

## Data

| Channel                   | Kind | Dir | Payload                                                                                                         |
| ------------------------- | ---- | --- | --------------------------------------------------------------------------------------------------------------- |
| `terminal:client-message` | msg  | v→m | `{ id, message }`; `message` is `stdin`, `resize` or `ping` (data-model.md)                                     |
| `terminal:close`          | msg  | v→m | `{ id }`                                                                                                        |
| `terminal:server-message` | msg  | m→v | `{ id, type: "stdout", text }`, `{ id, type: "status", data: { message, level } }`, `{ id, type: "connected" }` |

- A message for a terminal of another scope, or from a view that does not own
  it, or for none, is dropped.
- `terminal:server-message` goes to the owner only.
- `stdout` is sent with `send_appending_to` under the key
  `terminal:<scope>:<id>`; `status` and `connected` with `send_after` under
  the same key, so the view sees them in the order the core sent them.
- While the waiting `text` of a terminal is over 1 MiB, the core reads no
  more of its pty; it checks again every 20 ms.
- A shell that exits sends `stdout` `"\n\x1b[0m\x1b[1m[Process exited with code N]"`.
- A queue that reopens gets `connected` and the last output of each terminal
  it owns.

## The clipboard

When `navigator.clipboard` rejects (research R14), the terminal asks the core:

| Channel                    | Kind | Dir | Request  | Answer   | Views                               |
| -------------------------- | ---- | --- | -------- | -------- | ----------------------------------- |
| `terminal:clipboard-write` | req  | v→m | `string` | `null`   | a view that owns a running terminal |
| `terminal:clipboard-read`  | req  | v→m | `null`   | `string` | a view that owns a running terminal |

Any other view gets the error
`<channel> is answered only for a view with a running terminal`. The core
runs `/usr/bin/pbcopy` and `/usr/bin/pbpaste`; the text is never logged.

## Additions to messaging

`core/src/messaging` gains, beside `send_appending_to`:

| Function                                      | Effect                                                                                                          |
| --------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `Sender::send_after(view, channel, key, msg)` | ends the waiting message of `key` in the view's queue, so later appends start a new message, then appends `msg` |
| `Sender::appending_len(view, key) -> usize`   | the length in bytes of the `text` of `key`'s waiting message in the view's queue, 0 when none                   |

## Ending

| Event                                 | Effect                                                          |
| ------------------------------------- | --------------------------------------------------------------- |
| `terminal:close` from the owner       | `SIGHUP` to the shell; a node terminal's pod deleted; forgotten |
| the shell exits                       | the exit line above; a node terminal's pod deleted; forgotten   |
| its cluster disconnects or is removed | `SIGHUP`; pod deleted; forgotten (`Clusters::on_disconnected`)  |
| the application quits                 | `SIGTERM`, `SIGHUP`, `SIGKILL` if still running; pods deleted   |
| the owner's queue restarts or closes  | nothing; the shell keeps running                                |

After each `SIGHUP` above, the shell's process group gets `SIGKILL` if the
shell still runs 1 s later (research R12).

## What is never logged

Tokens, input, output and the environment. The log has the open of a
terminal with its scope, tab id and kind, its end with the exit code, and the
errors.
