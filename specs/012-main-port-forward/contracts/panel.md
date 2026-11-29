# Contract: The Port Forwards Panel and Its Scenario

Research R8, R10. The panel of the Tauri build's own cluster frame page
(`freelens-tauri/ui/src/renderer/port-forwards.ts`, used by `cluster.ts`).
The renderer's Port Forwarding view and dialog replace it in the spec that
runs the renderer in the Tauri build, on the same routes, channel and
storage.

## Elements

| Element             | Accessible name                                 | Notes                                                                                    |
| ------------------- | ----------------------------------------------- | ---------------------------------------------------------------------------------------- |
| `section`           | `Port forwards`                                 | hidden until the cluster is ready; outside the list area                                 |
| `select`            | `Kind`                                          | `pod`, `service`                                                                         |
| `input`             | `Namespace`, `Name`, `Port`, `Local port`       | `Local port` may be empty: any free port                                                 |
| `button`            | `Start`                                         | adds the entry and starts it                                                             |
| `table`             | `Forwards`                                      | one row per saved entry                                                                  |
| row cells           | kind, namespace, name, port, local port, status | status `Active` or `Disabled`                                                            |
| row buttons         | `Stop`, `Start`, `Remove`                       | `Stop` on an Active row, `Start` on a Disabled one                                       |
| `p` of role `alert` | —                                               | `One or more port-forwards could not be started`, or a start's or stop's failure message |

## Behaviour

- **Storage**: the `port_forwards` key of the frame's local storage file,
  through `lens-local-storage:read { clusterId }` and
  `lens-local-storage:write { clusterId, state }`; a write reads the file and
  replaces only that key. Entries as [data-model.md](../data-model.md)
  "Saved forward".
- **Restore**: once per page load, when the cluster is first ready: the
  Disabled entries are listed, then the Active or status-less ones are
  started together; the alert shows if any is refused or comes back
  Disabled.
- **Start**: `POST` with `port`, `forwardPort` (the entry's, `0` when empty)
  and `address` (the entry's, `localhost` for a new one); Active with the
  answered port, or Disabled with the failure shown.
- **Stop**: `DELETE` with `port` and `forwardPort`, then
  `wait-until-port-free` with the local port; Disabled. A failure keeps the
  status and shows the message.
- **Remove**: stop, a failure of a Disabled one ignored, then the entry is
  dropped.
- **Status**: each render gets every entry (`GET`) and shows Active with
  the answered port, or Disabled.

## The scenario `--scenario=port-forward`

For `measure-port-forward.mjs` (research R10). Once the sidebar shows and
the restore has ended, the page marks (`/api/mark?name=…`):

| Mark             | After                                                                                                                              |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `pf-restored`    | the restore; or `pf-restore-failed` when the alert shows                                                                           |
| `pf-stopped-<i>` | stop and the wait for the port of the i-th Active entry, in turn, from 10 s after `pf-restored`; `pf-stop-failed-<i>` on a failure |
| `pf-restarted`   | every entry started again on its last local port; `pf-restart-failed` on a failure                                                 |
| `pf-done`        | every entry stopped again, 10 s after `pf-restarted`                                                                               |

The page posts no other data; the script reads the local ports from the
local storage file.
