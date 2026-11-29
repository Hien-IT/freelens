# Data Model: Main Port Forward

Phase 1 of [plan.md](./plan.md). The core keeps the running forwards in
memory only; the view keeps the list of port forwards in the frame's local
storage. Nothing else is stored.

## In the core

### Key

What a forward is found by, as the Electron build finds it (research R1).

| Field       | Type     | From                                                       |
| ----------- | -------- | ---------------------------------------------------------- |
| `cluster`   | `String` | the cluster of the frame's host, never the request         |
| `kind`      | `String` | the second path segment, decoded (`pod`, `service`)        |
| `namespace` | `String` | the first path segment, decoded                            |
| `name`      | `String` | the third path segment, decoded                            |
| `port`      | `u16`    | the `port` query, an integer from 1 to 65535 (research R2) |

`forwardPort` and `address` are not part of the key: a start of a key that
runs answers its local port whatever they say (FR-001).

### Slot

One per key in the map of `PortForwards` (research R5).

```text
            start                 kubectl reports a port and the port answers
 (none) ─────────────► Starting ───────────────────────────────────────────► Running
   ▲                      │ failure (no report, no answer, kubectl ended,         │
   │                      │ a value refused, no proxy kubeconfig)                 │
   └──────────────────────┘                                                       │
   ▲                                                                              │
   └──────────── kubectl ended (stop, disconnect, quit, pod gone, its own error) ─┘
```

- **Starting**: the shared start; every start request of the key joins it
  and gets its outcome. A get answers `{ "port": null }`, a stop
  `{ "status": true }`, and neither changes it.
- **Running**: a forward:

  | Field        | Type     | Meaning                                                                       |
  | ------------ | -------- | ----------------------------------------------------------------------------- |
  | `local_port` | `u16`    | the port kubectl reported, the answer of every start and get                  |
  | `pid`        | `u32`    | kubectl's process, which `stop_all` signals                                   |
  | `ended`      | `bool`   | set by the reaper under the map's lock; a stop never signals an ended process |
  | `stop`       | `Notify` | wakes the reaper, the only owner of the process, to send `SIGTERM`            |

  It leaves the map as soon as kubectl ends, whatever ended it (FR-009); its
  reaper removes it only if the slot still holds it.

### Start request

| Field          | From the query | Rule                                                                                      |
| -------------- | -------------- | ----------------------------------------------------------------------------------------- |
| `port`         | `port`         | JavaScript `Number`; must be an integer from 1 to 65535, else refused before kubectl runs |
| `forward_port` | `forwardPort`  | JavaScript `Number`; the local port asked for when an integer from 1 to 65535, else `0`   |
| `address`      | `address`      | every whitespace character removed; `localhost` when missing                              |

A namespace, kind or name that is empty or begins with `-` is refused before
kubectl runs (FR-012). The texts of the failure messages print `port` and
`forwardPort` as JavaScript prints the numbers (research R2).

### Timing

| Field    | Default | Meaning                                               |
| -------- | ------- | ----------------------------------------------------- |
| `report` | 15 s    | how long kubectl has to print `Forwarding from … ->`  |
| `listen` | 15 s    | how long the reported port has to accept a connection |
| `retry`  | 500 ms  | the interval of the connection attempts               |

The tests shorten them (research R4, R9). The wait for a port to be free
has fixed values, 200 ms and 1 s, as the Electron build's (research R7).

## In the view

### Saved forward

An entry of the `port_forwards` array in the frame's local storage file, in
the form of the Electron build's `ForwardedPort` (research R8):

| Field         | Type                               | Notes                                                  |
| ------------- | ---------------------------------- | ------------------------------------------------------ |
| `kind`        | `string`                           | `pod` or `service`                                     |
| `namespace`   | `string`                           |                                                        |
| `name`        | `string`                           |                                                        |
| `port`        | `number`                           | the resource's port                                    |
| `forwardPort` | `number`                           | the last local port, `0` before the first start        |
| `protocol`    | `string`, optional                 | kept as saved; the panel writes `http` for a new entry |
| `status`      | `"Active" \| "Disabled"`, optional | missing counts as Active, as in the Electron build     |
| `address`     | `string`, optional                 | kept as saved; the panel writes `localhost`            |

Two entries are the same forward when kind, name, namespace and port are
equal, as `portForwardsEqual` decides; adding one that exists returns the
existing one (**Verified** in research R8).

```text
            start succeeded                   stop succeeded, or ended by itself
 Disabled ─────────────────────► Active ─────────────────────────────────────► Disabled
     ▲  start failed                │                                              │
     └──────────────────────────────┘                    remove: stop, then drop ◄─┘
```

The status shown is the one the core's get answers when the panel renders
(research R8); the saved one decides what the panel starts again when the
frame opens.
