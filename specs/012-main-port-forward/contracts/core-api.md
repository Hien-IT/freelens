# Contract: PortForwards, in the Core

Research R1, R5, R6. `PortForwards` is built at startup after `KubeTools`,
shared, cheap to clone, as `Terminals` is.

```rust
#[derive(Clone)]
pub struct PortForwards { /* the map of slots, the kube tools, the log, the timing */ }

/// The limits of a start (research R4); `Default` is 15 s, 15 s and 500 ms.
#[derive(Clone, Copy)]
pub struct Timing {
    pub report: Duration,
    pub listen: Duration,
    pub retry: Duration,
}

impl PortForwards {
    /// Subscribes to `clusters.on_disconnected` to end the forwards of a
    /// cluster that disconnects or leaves the catalog.
    pub fn new(clusters: &Clusters, tools: &KubeTools, log: Log) -> Self;

    /// `new` with other limits, for tests.
    pub fn with_timing(clusters: &Clusters, tools: &KubeTools, log: Log, timing: Timing) -> Self;

    /// Registers `wait-until-port-free`.
    pub fn register(&self, channels: &mut Channels) -> Result<(), DuplicateChannel>;

    /// Adds `GET`, `POST` and `DELETE /api/pods/port-forward/`, for the
    /// cluster frames.
    pub fn register_routes(&self, routes: &mut Routes) -> Result<(), DuplicateRoute>;

    /// `SIGTERM` to the kubectl of every forward of `cluster`.
    pub fn end_cluster(&self, cluster: &str);

    /// At quit, from the synchronous exit handler: `SIGTERM` to every
    /// forward's kubectl; the map is cleared.
    pub fn stop_all(&self);

    /// The process ids of the running forwards, for the tests of their end.
    pub fn pids(&self) -> Vec<u32>;
}

impl KubeTools {
    /// The bundled kubectl, which every port forward runs.
    pub fn bundled_kubectl(&self) -> &Path;
}
```

`Core` gains `pub port_forwards: PortForwards`. In `src/lib.rs`, `build()`
creates it after `KubeTools` and registers its channel; `run()` registers
its routes after `kube_tools::register_routes`, and the `RunEvent::Exit`
handler calls `port_forwards.stop_all()` before `quitting.disconnect_all()`.

Rules:

- No other area starts a port forward; the routes are its only entry.
- Only the reaper of a forward waits for its process and signals it, woken
  by a stop or a disconnect; only `stop_all`, which runs when no task will,
  signals it by its process id, and only while it is not marked ended.
- The secret reaches kubectl only through `env::with_access`.
