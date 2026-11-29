# Contract: wait-until-port-free

Research R7. The one channel of the section "main-port-forward" of the
channel list.

| Channel                | Kind | Dir | Request             | Answer |
| ---------------------- | ---- | --- | ------------------- | ------ |
| `wait-until-port-free` | req  | v→m | `{ "port": <any> }` | none   |

Answered by the core for every view, the main window included.

## Behaviour

1. `port` that is not a JSON integer from 1 to 65535 (`0`, `65536`, `1.5`,
   `null`, a string, a missing member): the request fails at once with
   `"<port as JSON>" is not a port`, and nothing is checked.
2. Otherwise the core connects to `127.0.0.1:<port>` at once, then every
   200 ms:
   - the connection is refused: the request answers, with no value;
   - the connection succeeds: it is closed, and the core tries again;
   - any other error: the request fails with its message.
3. 1 s after the request, if it has not answered, it fails with `timeout`.

The view calls it after a stop answered, with the forward's local port, so
that a start right after it finds the port free.
