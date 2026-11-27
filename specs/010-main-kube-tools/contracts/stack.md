# Contract: The Routes and Channels of main-kube-tools

Research R8, R10. `<kubectl>` is the kubectl of the cluster
([kubectl.md](./kubectl.md)); `<kc>` and `<cache>` its proxy kubeconfig and
cache directory ([access.md](./access.md)). kubectl runs with the shell sync's
environment plus `KUBECACHEDIR=<cache>` and `FREELENS_PROXY_TOKEN`, each output
limited to 1 MiB. "stderr, else the message" means kubectl's stderr when it
is not empty, else `Command failed: <kubectl> <args joined by spaces>`, or the
error of a run that could not start or overran the limit.

## `POST /api/stack`

Cluster frames only; the cluster is the frame's. Body: a JSON string, the
manifest.

| Case                                                                     | Answer                                                                                                                                                                                                    |
| ------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| the body is not JSON                                                     | `500`, `text/plain`, `Oops, something went wrong.\nError: Invalid request payload JSON format`                                                                                                            |
| the JSON is not a string                                                 | `400`, `application/json`, Joi's `ValidationError`: `{"_original":<body>,"details":[{"message":"\"value\" must be a string","path":[],"type":"string.base","context":{"label":"value","value":<body>}}]}` |
| the manifest is not one YAML document: empty, `null`, invalid or several | `500`, `text/plain`, the core's text naming the cause (FR-001); a scalar or a list goes to kubectl, whose refusal is the next row but one                                                                 |
| kubectl succeeds                                                         | `200`, `application/json`, `{"callWasSuccessful":true,"response":"<stdout>"}`                                                                                                                             |
| kubectl fails                                                            | `200`, `application/json`, `{"callWasSuccessful":false,"error":"<stderr, else the message>"}`                                                                                                             |

Before kubectl: `status`, `metadata.resourceVersion` and
`metadata.annotations["kubectl.kubernetes.io/last-applied-configuration"]`
removed; the object written as YAML to `<real path of the temporary directory>/<32 hex>/resource.yaml`
(`0600`), the directory removed afterwards. Arguments:
`apply --kubeconfig <kc> --cache-dir <cache> -o json -f <file>`.

## `PATCH /api/stack`

Cluster frames only. Body: JSON `{name, kind, ns?, patch}`, `name` and `kind`
strings, `ns` a string when present, `patch` an array of objects that each
have a string `op`.

| Case                         | Answer                                                                                        |
| ---------------------------- | --------------------------------------------------------------------------------------------- |
| the body is not JSON         | as for `POST /api/stack`                                                                      |
| the body breaks a rule above | `400`, `application/json`, Joi's `ValidationError` for the first broken rule, as Joi words it |
| kubectl succeeds             | `200`, `application/json`, kubectl's stdout as it is                                          |
| kubectl fails                | `500`, `text/plain`, stderr, else the message                                                 |

Arguments: `--kubeconfig <kc> --cache-dir <cache> patch <kind> <name>
[--namespace <ns>] --type json --patch <patch as JSON> -o json`.

## `kubectl-apply-all` and `kubectl-delete-all`

Request channels. Request `{clusterId, resources: string[], extraArgs:
string[]}`; answer `{callWasSuccessful: true, response: <stdout>}` or
`{callWasSuccessful: false, error}`.

| Case                                               | Answer                                                       |
| -------------------------------------------------- | ------------------------------------------------------------ |
| a cluster frame names a cluster other than its own | refused with an error, logged; nothing runs                  |
| the catalog has no such cluster                    | `error`: `No cluster found for clusterId="<id>"`             |
| kubectl succeeds                                   | `response`: stdout                                           |
| kubectl fails                                      | `error`: stderr after its first `.yaml": `, else the message |

Each resource written as `<index>.yaml` (`0600`) in `<temp>/<32 hex>/`,
removed afterwards. Arguments: `<apply|delete> --kubeconfig <kc> --cache-dir
<cache> <extraArgs> -f <dir>`; apply's `extraArgs` is `-o json` when the
request has none.
