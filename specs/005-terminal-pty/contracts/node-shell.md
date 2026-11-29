# Contract: The Node Terminal

FR-010; research R11. As `main/shell-session/node-shell-session/node-shell-session.ts`.

## The pod

`kube-system/node-shell-<uuid v4>`, created through the cluster's client of
spec 009:

| Field                                    | Value                                                                  |
| ---------------------------------------- | ---------------------------------------------------------------------- |
| `spec.nodeName`                          | the node                                                               |
| `spec.restartPolicy`                     | `Never`                                                                |
| `spec.terminationGracePeriodSeconds`     | `0`                                                                    |
| `spec.hostPID`, `hostIPC`, `hostNetwork` | `true`                                                                 |
| `spec.tolerations`                       | `[{ "operator": "Exists" }]`                                           |
| `spec.priorityClassName`                 | `system-node-critical`                                                 |
| `spec.imagePullSecrets`                  | `[{ "name": <imagePullSecret> }]` when the cluster's preference is set |
| container `shell`                        | `stdin`, `stdinOnce`, `tty`                                            |

By the node's `status.nodeInfo.operatingSystem` and `osImage`:

| Node                                      | Image                                          | Container                                                                                                                                 |
| ----------------------------------------- | ---------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| Linux, `osImage` starts `Bottlerocket OS` | `nodeShellImage` or `docker.io/library/alpine` | privileged; `nsenter -t 1 -m -u -i -n -p -- apiclient exec admin bash -l`                                                                 |
| Linux, other; or unknown (a log warning)  | the same                                       | privileged; `nsenter -t 1 -m -u -i -n -p -- sh -c "command -v bash >/dev/null && exec bash -l \|\| exec sh -l"`                           |
| Windows                                   | `mcr.microsoft.com/powershell`                 | host process as `NT AUTHORITY\SYSTEM`; `cmd.exe /c %CONTAINER_SANDBOX_MOUNT_POINT%\Program Files\PowerShell\latest\pwsh.exe -nol -wd C:\` |

## The wait

A watch of the pod in `kube-system` after `Creating node shell pod ...` and
`Waiting for the node shell pod ...`:

| Event                      | Effect                                                   |
| -------------------------- | -------------------------------------------------------- |
| phase `Running`            | the attach starts                                        |
| phase `Failed`             | error: its status message, else `<reason> (exit code N)` |
| 2 minutes                  | error: `Pod creation timed out`                          |
| the terminal closes        | the wait ends                                            |
| an error of the API server | status error `Error occurred: <message>`                 |

Each error is the status error `Error occurred: <error>` (for a failed pod
`Failed to be created: <message or reason>`), then
`Failed to open the shell session: failed to create node pod`, as the
Electron build reports a `ShellOpenError`. A terminal closed during the wait
reports nothing.

Every error ends the terminal and deletes the pod.

## The attach

The cluster's kubectl (spec 010's `for_cluster`) runs in the pty:
`--cache-dir <the proxy kubeconfig's cache> attach -q -i -t -n kube-system <pod>`,
in the environment of a cluster terminal (contracts/environment.md, steps 1
to 3), with the proxy kubeconfig. The attach is an upgrade, which the access
of spec 010 passes through (research R11).

## The removal

The pod is deleted once its creation request has settled, when the terminal
ends for any reason of contracts/channels.md "Ending", and when the open
fails. A reload of the view keeps the pod and the attach.
