# Contract: KubeTools, for the Other Core Areas

Research R2 to R9. `KubeTools` is built at startup after `Clusters`, and
shared, cheap to clone, as `Clusters` is. The terminal of spec 005, helm and
port-forward take their kubectl, helm, proxy kubeconfig and environment from
it.

```rust
#[derive(Clone)]
pub struct KubeTools { /* the access, the proxy kubeconfigs, the preparations */ }

/// What `Kubectl::path` reports while it prepares, all optional; cheap to
/// clone, so that a preparation can replay its phase and problems to a
/// caller that joins it.
#[derive(Clone, Default)]
pub struct Progress {
    pub on_phase: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub on_download: Option<Arc<dyn Fn(u64, Option<u64>) + Send + Sync>>,
    pub on_problem: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

pub enum WhenBundleUnusable { UsePath, Refuse }

pub struct Tools {
    pub kubectl: PathBuf,
    pub helm: PathBuf,
    pub path_prefix: Vec<PathBuf>,
    pub path_suffix: Vec<PathBuf>,
}

pub struct ProxyKubeconfig {
    pub kubeconfig: PathBuf,
    pub cache: PathBuf,
}

impl KubeTools {
    /// `paths` names the bundled binaries' directory and the system's
    /// temporary directory.
    pub fn new(clusters: &Clusters, catalog: &Catalog, stores: &Stores, log: Log,
               paths: Paths) -> Self;

    /// The kubectl to run for a cluster's version, prepared as kubectl.md says.
    pub async fn kubectl_for(&self, cluster_id: &str, progress: &Progress,
                             when: WhenBundleUnusable) -> Result<PathBuf, String>;

    /// The proxy kubeconfig of a cluster, written when missing; opens the
    /// listener the first time. Refuses a cluster not in the catalog.
    pub async fn proxy_kubeconfig(&self, cluster_id: &str) -> Result<ProxyKubeconfig, String>;

    /// The tools of a terminal opened outside any cluster.
    pub fn without_cluster(&self) -> Tools;

    /// The tools of a cluster terminal. Refuses a cluster that is not in the
    /// catalog or not connected, and never connects it (C15).
    pub async fn for_cluster(&self, cluster_id: &str, progress: &Progress) -> Result<Tools, String>;

    /// The environment of a tool: `base` copied and composed as research R9
    /// says; with `access`, the proxy kubeconfig's variables and the secret.
    pub fn environment(&self, base: &Env, tools: &Tools, access: Option<&ProxyKubeconfig>,
                       https_proxy: Option<&str>) -> Env;
}

/// Registers `kubectl-apply-all` and `kubectl-delete-all`, with the other
/// channels of the core.
pub fn register_channels(channels: &mut Channels, tools: &KubeTools)
    -> Result<(), DuplicateChannel>;

/// Adds `POST` and `PATCH /api/stack`, beside the `/api-kube/` routes.
pub fn register_routes(routes: &mut Routes, tools: &KubeTools)
    -> Result<(), DuplicateRoute>;
```

Rules:

- No other area writes a proxy kubeconfig, holds the secret or binds a port
  for a tool: it asks `KubeTools`.
- A process started with `environment(.., Some(..), ..)` reaches the cluster
  only while it is connected; it learns of a disconnect from the `503` of
  [access.md](./access.md), as in the Electron build.
- The secret is only ever put into an environment by `environment`.
