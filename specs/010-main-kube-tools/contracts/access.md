# Contract: The Access Through the Application

Research R2 to R4. How a tool the core starts reaches a cluster, and what it
is given for that.

## The listener

- `127.0.0.1`, a port the system picks, bound the first time a proxy
  kubeconfig is written in a run and kept until quit. Nothing listens before
  (FR-017).
- TLS 1.2 or 1.3, ALPN `http/1.1` only, HTTP/1.1. The certificate is made at
  startup and held in memory: self-signed, `cA:true`, ECDSA P-256, SAN IP
  `127.0.0.1` and DNS `localhost`, valid one year from startup.
- The port is logged once: `[KUBE-TOOLS]: listening on 127.0.0.1:<port>`.
- The certificate is a certificate authority used as the server's own, as
  the Electron build's is: kubectl's Go verifier accepts it; webpki, which the
  core's tests would otherwise use, refuses it (`CaUsedAsEndEntity`), so the
  tests trust exactly that certificate.

## A request

`https://127.0.0.1:<port>/<cluster id>/<API path>?<query>`. Checked in this
order; the first that fails answers, and the request goes no further:

| Check                                                          | Answer when it fails                                                                  |
| -------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| the path is normalized (R9 of spec 009)                        | `400` `Bad Request`, `text/plain`                                                     |
| `Host` is `127.0.0.1:<port>`; no `Origin` header               | `403` `Forbidden`, `text/plain`                                                       |
| `Authorization: Bearer <secret>`, compared as research R3 says | `403` `Forbidden`, `text/plain`                                                       |
| the first segment is a cluster id of the catalog               | `404` `Not Found`, `text/plain`                                                       |
| the cluster is connected                                       | `503`, the `Status` "Cluster `<id>` is not connected" of spec 009's api-kube contract |

Every answer carries `Cache-Control: no-store`. A refusal is logged with its
check, never with a header's value.

An upgrade (`Connection: upgrade`, as kubectl's exec, attach and
port-forward send) that passes the checks is passed through, as the Electron
build's proxy passes it (`specs/005-terminal-pty`, research R11): the request
goes to the API server with the context's credentials and its `Upgrade`; on
`101` the tool gets `101` with the API server's `Upgrade`, and its connection
and the API server's are joined until either ends or the cluster
disconnects; any other answer goes back whole.

Then the request goes to the cluster's API server through `ClusterClient::send`
of spec 009, the cluster segment removed: the method, the rest of the path,
the query and the body; the request headers by the rules of
`specs/009-main-cluster-connection/contracts/api-kube.md`, so `Authorization`,
`Cookie` and `Origin` never reach the API server. The answer:

- the API server's status and headers, by the same rules, with
  `Cache-Control: no-store`; a `3xx` `Location` inside the API server's base
  path rewritten to `/<cluster id><path>` with its query and fragment, any
  other left alone;
- the body streamed as it arrives; a request whose query sets `watch` or
  `follow` (not `false`, `f` or `0`) may be quiet for 4 h between chunks, any
  other for 30 s, after which it ends;
- an error before the head: `500` `Oops, something went wrong.\n<error>`;
  after it, the body just ends;
- the forwarded request ends when kubectl closes the connection, when the
  cluster is disconnected, and when the core quits.

## The secret

- 32 random bytes, hex, made at startup, never written to a file or the log.
- Given to every tool the core starts as `FREELENS_PROXY_TOKEN`.

## The proxy kubeconfig

`<data>/proxy-kubeconfigs/kubeconfig-<cluster id>`, mode `0600`, in a
directory of mode `0700`; its cache directory
`<data>/proxy-kubeconfigs/kubecache-<cluster id>`, mode `0700`. Written when a
tool first needs it in a run or when it has gone, written again when the
cluster's `defaultNamespace` setting changes, removed with the cache
directory when the cluster is deleted or leaves the catalog, kept otherwise.
Its content, with `<context>` the cluster's context name:

```yaml
apiVersion: v1
kind: Config
preferences: {}
current-context: <context>
clusters:
  - name: <context>
    cluster:
      certificate-authority-data: <base64 of the certificate's PEM>
      server: https://127.0.0.1:<port>/<cluster id>
      insecure-skip-tls-verify: false
contexts:
  - name: <context>
    context:
      cluster: <context>
      user: proxy
      namespace: <defaultNamespace setting, else the context's namespace; absent when neither>
users:
  - name: proxy
    user:
      exec:
        apiVersion: client.authentication.k8s.io/v1
        command: /bin/sh
        args:
          - -c
          - printf '{"apiVersion":"client.authentication.k8s.io/v1","kind":"ExecCredential","status":{"token":"%s"}}' "$FREELENS_PROXY_TOKEN"
        interactiveMode: Never
```

The keys follow what the Electron build writes through client-node; their
order and quoting are the core's YAML writer's. The path is logged, never the
content.
