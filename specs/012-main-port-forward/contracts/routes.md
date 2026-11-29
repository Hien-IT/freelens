# Contract: The Routes of main-port-forward

Research R2 to R6. Three routes of a cluster frame's host, rows of the route
table of `specs/004-cluster-frames/contracts/routes.md`:

| Method | Path                                               | Audience   | Answers                                        |
| ------ | -------------------------------------------------- | ---------- | ---------------------------------------------- |
| POST   | `/api/pods/port-forward/{namespace}/{kind}/{name}` | `Clusters` | starts a forward, or answers the running one   |
| GET    | the same                                           | `Clusters` | the local port of the running forward, or none |
| DELETE | the same                                           | `Clusters` | stops the running forward                      |

Each is added as the prefix `/api/pods/port-forward/`; the cluster is the
one the host names (`View::Cluster`), never one the request names.

## The request

- **Path**: after the prefix, exactly three segments
  `{namespace}/{kind}/{name}`, each percent-decoded as UTF-8. Another number
  of segments, or an escape that is not valid UTF-8, gets `404`, empty. A segment that is empty or begins
  with `-` finds no forward, and a start with one is refused before kubectl
  runs (FR-012).
- **Query**: `port`, `forwardPort` and, for `POST`, `address`, read as
  [data-model.md](../data-model.md) "Start request" says. The Electron
  build's store sends `?port=<n>&forwardPort=<n>&address=<a>` for a start and
  `?port=<n>&forwardPort=<n>` for a get and a stop.
- **Body**: ignored.

## The answers

Every answer has `Content-Type: application/json` and
`Cache-Control: no-store`.

| Case                                                                                   | Status | Body                                                                                                              |
| -------------------------------------------------------------------------------------- | ------ | ----------------------------------------------------------------------------------------------------------------- |
| `POST`, a forward of the key runs                                                      | `200`  | `{"port":<its local port>}`                                                                                       |
| `POST`, a new forward started (FR-002 to FR-004)                                       | `200`  | `{"port":<the port kubectl reported>}`                                                                            |
| `POST`, kubectl did not start forwarding (no report, no answer, ended)                 | `400`  | `{"message":"Failed to forward port <port> to <forwardPort>"}`, `to random port` when no local port was asked for |
| `POST`, failure before kubectl runs (a refused value, no proxy kubeconfig, no kubectl) | `400`  | `{"message":"Failed to forward port <port>"}`                                                                     |
| `GET`, a forward of the key runs                                                       | `200`  | `{"port":<its local port>}`                                                                                       |
| `GET`, none runs (none started, starting, stopped, ended)                              | `200`  | `{"port":null}`                                                                                                   |
| `DELETE`, whether or not a forward runs                                                | `200`  | `{"status":true}`                                                                                                 |
| any method from the main window                                                        | `404`  | empty                                                                                                             |
| a path that is not three segments                                                      | `404`  | empty                                                                                                             |

The Electron router answers `404` for an empty segment too, since its
parameters match no empty text; no view of either build sends one.

`<port>` and `<forwardPort>` are the query's values as JavaScript prints
`Number(value)`: `80`, `0`, `NaN`. Concurrent `POST`s of one key share one
start and its answer (research R5).

## What a start runs

```text
<bundled kubectl> --kubeconfig <proxy kubeconfig> --cache-dir <cache dir>
  port-forward --address <address> -n <namespace> <kind>/<name> <forwardPort>:<port>
```

with the shell sync's environment plus `KUBECACHEDIR` and the secret of the
access (`env::with_access`), no shell, standard input closed, standard
output and standard error read until kubectl ends.

It counts as started when a line of its standard output matches
`^forwarding from (?<address>.+) ->` (case-insensitive) within 15 s and the
reported port then accepts a connection on the first address of the request,
tried every 500 ms, within 15 s.

## The life of a forward

- It is listed from the moment it counts as started, and forgotten as soon as
  its kubectl ends.
- A stop wakes the forward's reaper, which sends `SIGTERM` to its kubectl,
  and answers at once. The Electron build's failure answer,
  `400` `{"message":"error stopping a forward port <port>"}`, is unreachable
  in both builds: `kill()` does not throw there, and the core's stop cannot
  fail.
- When its cluster disconnects, is deleted or leaves the catalog, its kubectl
  gets `SIGTERM`.
- When the application quits, every kubectl of a forward gets `SIGTERM`
  from the exit handler.

## The log

| When                        | Line                                                                                                              |
| --------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| a new forward is being made | `Creating a new port-forward <namespace>/<kind>/<name>:<port>`                                                    |
| kubectl did not start       | `[PORT-FORWARD-ROUTE]: failed to start a port-forward {"namespace":…,"port":…,"resourceType":…,"resourceName":…}` |
| a failure before kubectl    | `[PORT-FORWARD-ROUTE]: failed to open a port-forward: <error> {…the same fields…}`                                |

No line holds the environment of kubectl, the secret, or kubectl's output.
