/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The kube tools of the core (`specs/010-main-kube-tools`): the
//! version-matched kubectl, the access through the application that tools
//! reach a cluster by, the proxy kubeconfigs, the `/api/stack` routes and
//! the channels of main-kube-tools, and the kube tools of C15
//! (contracts/kube-tools-api.md).

pub mod access;
pub mod applier;
pub mod env;
pub mod kubectl;
pub mod proxy_kubeconfig;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue};
use http::{Method, Request, Response, StatusCode};
use serde_json::{Value, json};

use self::access::{Access, Limits};
use self::applier::{AllRequest, Run};
use self::env::{ClusterAccess, Tools};
use self::kubectl::{Kubectl, Preparer, Progress, Settings, Versions, WhenBundleUnusable};
use self::proxy_kubeconfig::{Content, ProxyKubeconfig, ProxyKubeconfigs};
use crate::catalog::{Catalog, CatalogEvent};
use crate::cluster::Clusters;
use crate::foundation::download::Trust;
use crate::foundation::shell_env::Env;
use crate::messaging::{ChannelError, Channels, DuplicateChannel, Log, RequestChannel, View};
use crate::routes::{Audience, DuplicateRoute, Routes};
use crate::stores::{StoreName, Stores};

/// `kubectlApplyAllChannel` and `kubectlDeleteAllChannel` of
/// `common/kube-helpers/channels.ts`.
pub const APPLY_ALL: RequestChannel<Value, Value> = RequestChannel::new("kubectl-apply-all");
pub const DELETE_ALL: RequestChannel<Value, Value> = RequestChannel::new("kubectl-delete-all");

/// Where the bundled binaries are, and the system's temporary directory.
#[derive(Debug, Clone)]
pub struct Paths {
    /// `<resources>/arm64`, with `kubectl` and `helm`.
    pub bundled: PathBuf,
    pub temp: PathBuf,
}

struct Inner {
    clusters: Clusters,
    catalog: Catalog,
    stores: Stores,
    log: Log,
    paths: Paths,
    preparer: Arc<Preparer>,
    access: Access,
    proxies: ProxyKubeconfigs,
}

/// The shared handle; cheap to clone.
#[derive(Clone)]
pub struct KubeTools {
    inner: Arc<Inner>,
}

impl KubeTools {
    pub fn new(
        clusters: &Clusters,
        catalog: &Catalog,
        stores: &Stores,
        log: Log,
        paths: Paths,
    ) -> Self {
        Self::with(
            clusters,
            catalog,
            stores,
            log,
            paths,
            Versions::embedded(),
            Trust::Platform,
            Limits::default(),
        )
    }

    /// `new` with other versions, trust and limits, for tests.
    #[allow(clippy::too_many_arguments)]
    pub fn with(
        clusters: &Clusters,
        catalog: &Catalog,
        stores: &Stores,
        log: Log,
        paths: Paths,
        versions: Versions,
        trust: Trust,
        limits: Limits,
    ) -> Self {
        let data_dir = stores.data_dir().to_path_buf();
        let preparer = Preparer::new(
            Arc::new(versions),
            paths.bundled.join("kubectl"),
            data_dir.join("binaries").join("kubectl"),
            trust,
            Arc::clone(&log),
        );
        let tools = Self {
            inner: Arc::new(Inner {
                clusters: clusters.clone(),
                catalog: catalog.clone(),
                stores: stores.clone(),
                access: Access::with_limits(clusters, catalog, Arc::clone(&log), limits),
                proxies: ProxyKubeconfigs::new(&data_dir, Arc::clone(&log)),
                log,
                paths,
                preparer,
            }),
        };
        // The life of the proxy kubeconfigs (research R4).
        let weak = Arc::downgrade(&tools.inner);
        stores.on_change(move |store, _| {
            if store == StoreName::Cluster
                && let Some(inner) = weak.upgrade()
            {
                Self { inner }.cluster_store_changed();
            }
        });
        let weak = Arc::downgrade(&tools.inner);
        catalog.subscribe(move |event| {
            if let CatalogEvent::ClusterRemoved(id) = event
                && let Some(inner) = weak.upgrade()
            {
                inner.proxies.clear(id);
            }
        });
        tools
    }

    pub fn access(&self) -> &Access {
        &self.inner.access
    }

    pub fn proxies(&self) -> &ProxyKubeconfigs {
        &self.inner.proxies
    }

    /// The bundled kubectl, which every port forward runs
    /// (`specs/012-main-port-forward`, research R3).
    pub fn bundled_kubectl(&self) -> &Path {
        self.inner.preparer.bundled_path()
    }

    /// The settings `kubectl.ts` reads, now.
    pub fn settings(&self) -> Settings {
        let preferences = self.inner.stores.preferences();
        let model = self.inner.stores.model(StoreName::User);
        let text = |key: &str| {
            model["preferences"][key]
                .as_str()
                .unwrap_or_default()
                .to_string()
        };
        Settings {
            download: preferences.download_kubectl_binaries,
            kubectl_path: preferences.kubectl_binaries_path,
            download_dir: preferences.download_binaries_path,
            mirror: text("downloadMirror"),
            custom_mirror: text("downloadCustomMirror"),
            https_proxy: preferences.https_proxy,
            allow_untrusted: preferences.allow_untrusted_cas,
        }
    }

    /// The `Kubectl` of a cluster's version, as its store entry records it.
    pub fn kubectl(&self, cluster_id: &str) -> Kubectl {
        let version = self
            .inner
            .catalog
            .store_entry(cluster_id)
            .and_then(|entry| {
                entry
                    .get("metadata")?
                    .get("version")?
                    .as_str()
                    .map(str::to_string)
            });
        Kubectl::new(
            Arc::clone(&self.inner.preparer),
            self.settings(),
            version.as_deref(),
        )
    }

    /// The kubectl to run for a cluster (contracts/kubectl.md).
    pub async fn kubectl_for(
        &self,
        cluster_id: &str,
        progress: &Progress,
        when: WhenBundleUnusable,
    ) -> Result<PathBuf, String> {
        self.kubectl(cluster_id).path(progress, when).await
    }

    /// What the proxy kubeconfig of a cluster says now.
    fn content(&self, cluster_id: &str, port: u16) -> Result<String, String> {
        let source = self
            .inner
            .catalog
            .cluster(cluster_id)
            .ok_or_else(|| format!("Cluster \"{cluster_id}\" is not registered"))?;
        let setting = self
            .inner
            .catalog
            .store_entry(cluster_id)
            .and_then(|entry| {
                entry
                    .get("preferences")?
                    .get("defaultNamespace")?
                    .as_str()
                    .map(str::to_string)
            })
            .filter(|namespace| !namespace.is_empty());
        let namespace = setting.or_else(|| {
            let bytes = std::fs::read(&source.kubeconfig_path).ok()?;
            let text = crate::catalog::kubeconfig::decode(&bytes).ok()?;
            let document = crate::catalog::kubeconfig::parse_yaml(&text).ok()??;
            proxy_kubeconfig::context_namespace(&document, &source.context_name)
        });
        proxy_kubeconfig::render(&Content {
            context: &source.context_name,
            cluster_id,
            port,
            certificate_pem: self.inner.access.certificate_pem(),
            namespace: namespace.as_deref(),
        })
    }

    /// The proxy kubeconfig of a cluster, written when missing; the first
    /// call opens the listener (FR-014, FR-017).
    pub async fn proxy_kubeconfig(&self, cluster_id: &str) -> Result<ProxyKubeconfig, String> {
        let source = self
            .inner
            .catalog
            .cluster(cluster_id)
            .ok_or_else(|| format!("Cluster \"{cluster_id}\" is not registered"))?;
        let port = self.inner.access.listen().await?;
        self.inner
            .proxies
            .ensure(cluster_id, &source.context_name, || {
                self.content(cluster_id, port)
            })
    }

    /// The cluster store changed: the files of a cluster that left it go,
    /// the others follow its default namespace.
    fn cluster_store_changed(&self) {
        for id in self.inner.proxies.on_disk() {
            if self.inner.catalog.store_entry(&id).is_none() {
                self.inner.proxies.clear(&id);
            } else if let Some(port) = self.inner.access.bound()
                && let Ok(content) = self.content(&id, port)
            {
                self.inner.proxies.update(&id, &content);
            }
        }
    }

    /// The tools of a terminal opened outside any cluster.
    pub fn without_cluster(&self) -> Tools {
        let settings = self.settings();
        let preferences = self.inner.stores.preferences();
        env::without_cluster(
            settings.download,
            settings.kubectl_path.as_deref(),
            preferences.helm_binaries_path.as_deref(),
            &self.inner.paths.bundled,
        )
    }

    /// The tools of a cluster terminal; refused for a cluster that is not in
    /// the catalog or not connected, which is never connected here (C15).
    pub async fn for_cluster(
        &self,
        cluster_id: &str,
        progress: &Progress,
    ) -> Result<Tools, String> {
        if self.inner.catalog.cluster(cluster_id).is_none() {
            return Err(format!("Cluster \"{cluster_id}\" is not registered"));
        }
        let connected = self
            .inner
            .clusters
            .state(cluster_id)
            .is_some_and(|state| !state.disconnected);
        if !connected {
            return Err(format!("Cluster \"{cluster_id}\" is not connected"));
        }
        let kubectl = self.kubectl(cluster_id);
        let path = kubectl.path(progress, WhenBundleUnusable::UsePath).await?;
        let preferences = self.inner.stores.preferences();
        Ok(env::for_cluster(
            preferences.download_kubectl_binaries,
            path,
            kubectl.version_matched_path(),
            preferences.helm_binaries_path.as_deref(),
            &self.inner.paths.bundled,
        ))
    }

    /// The environment of a tool or terminal (research R9).
    pub fn environment(
        &self,
        base: &Env,
        tools: &Tools,
        access: Option<&ProxyKubeconfig>,
        https_proxy: Option<&str>,
    ) -> Env {
        let access = access.map(|access| ClusterAccess {
            kubeconfig: &access.kubeconfig,
            cache: &access.cache,
            secret: self.inner.access.secret(),
        });
        env::compose(base, tools, access.as_ref(), https_proxy)
    }

    /// The kubectl, the proxy kubeconfig and the environment of the
    /// applier's run for a cluster, in the Electron build's order.
    async fn run_parts(&self, cluster_id: &str) -> Result<(PathBuf, ProxyKubeconfig, Env), String> {
        let kubectl = self
            .kubectl_for(
                cluster_id,
                &Progress::default(),
                WhenBundleUnusable::UsePath,
            )
            .await?;
        let access = self.proxy_kubeconfig(cluster_id).await?;
        let shell = self.inner.clusters.shell().vars().await;
        let env = env::with_access(&shell, &access.cache, self.inner.access.secret());
        Ok((kubectl, access, env))
    }

    async fn post_stack(&self, request: Request<Vec<u8>>, view: View) -> Response<Vec<u8>> {
        let View::Cluster(cluster_id) = view else {
            return respond(400, "application/json", b"Cluster missing".to_vec());
        };
        let Some(payload) = payload_of(request.body()) else {
            return invalid_json();
        };
        let manifest = match applier::validate_manifest(&payload) {
            Ok(manifest) => manifest,
            Err(error) => return respond_json(400, &error),
        };
        let (kubectl, access, env) = match self.run_parts(&cluster_id).await {
            Ok(parts) => parts,
            Err(error) => return respond(500, "text/plain", error.into_bytes()),
        };
        let run = Run {
            kubectl: &kubectl,
            access: &access,
            env: &env,
            temp: &self.inner.paths.temp,
            log: &self.inner.log,
        };
        match applier::create(&run, manifest).await {
            Ok(result) => respond_json(200, &applier::result_json(result)),
            Err(error) => respond(500, "text/plain", error.into_bytes()),
        }
    }

    async fn patch_stack(&self, request: Request<Vec<u8>>, view: View) -> Response<Vec<u8>> {
        let View::Cluster(cluster_id) = view else {
            return respond(400, "application/json", b"Cluster missing".to_vec());
        };
        let Some(payload) = payload_of(request.body()) else {
            return invalid_json();
        };
        let body = match applier::validate_patch(&payload) {
            Ok(body) => body,
            Err(error) => return respond_json(400, &error),
        };
        let (kubectl, access, env) = match self.run_parts(&cluster_id).await {
            Ok(parts) => parts,
            Err(error) => return respond(500, "text/plain", error.into_bytes()),
        };
        let run = Run {
            kubectl: &kubectl,
            access: &access,
            env: &env,
            temp: &self.inner.paths.temp,
            log: &self.inner.log,
        };
        let patch = body.patch.cloned().unwrap_or(Value::Null);
        match applier::patch(&run, body.name, body.kind, &patch, body.ns).await {
            Ok(stdout) => respond(200, "application/json", stdout.into_bytes()),
            Err(error) => respond(500, "text/plain", error.into_bytes()),
        }
    }

    async fn all(
        &self,
        channel: &str,
        command: &str,
        request: Value,
        view: View,
    ) -> Result<Value, ChannelError> {
        let request = AllRequest::from_value(&request);
        crate::cluster::channels::own(&self.inner.clusters, channel, &view, &request.cluster_id)?;
        if self
            .inner
            .catalog
            .store_entry(&request.cluster_id)
            .is_none()
        {
            return Ok(json!({
                "callWasSuccessful": false,
                "error": format!("No cluster found for clusterId=\"{}\"", request.cluster_id),
            }));
        }
        let extra_args = match (command, request.extra_args) {
            (_, Some(extra_args)) => extra_args,
            ("apply", None) => vec!["-o".into(), "json".into()],
            (_, None) => Vec::new(),
        };
        let (kubectl, access, env) = self
            .run_parts(&request.cluster_id)
            .await
            .map_err(ChannelError::from)?;
        let run = Run {
            kubectl: &kubectl,
            access: &access,
            env: &env,
            temp: &self.inner.paths.temp,
            log: &self.inner.log,
        };
        Ok(applier::result_json(
            applier::all(&run, command, &request.resources, &extra_args).await,
        ))
    }
}

/// The body read as the router's Subtext reads JSON: none is `null`.
fn payload_of(body: &[u8]) -> Option<Value> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Some(Value::Null);
    }
    serde_json::from_slice(body).ok()
}

/// An answer of a route with `Cache-Control: no-store`; the port forwards'
/// routes answer with it too.
pub(crate) fn respond(status: u16, content_type: &'static str, body: Vec<u8>) -> Response<Vec<u8>> {
    let mut response = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .body(body)
        .expect("a valid response");
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn respond_json(status: u16, body: &Value) -> Response<Vec<u8>> {
    respond(status, "application/json", body.to_string().into_bytes())
}

/// Subtext's error for a body that is not JSON, as freelens-proxy answers a
/// throw of the router.
fn invalid_json() -> Response<Vec<u8>> {
    respond(
        500,
        "text/plain",
        b"Oops, something went wrong.\nError: Invalid request payload JSON format".to_vec(),
    )
}

/// `kubectl-apply-all` and `kubectl-delete-all`.
pub fn register_channels(
    channels: &mut Channels,
    tools: &KubeTools,
) -> Result<(), DuplicateChannel> {
    for (channel, command) in [(APPLY_ALL, "apply"), (DELETE_ALL, "delete")] {
        let tools = tools.clone();
        channels.answer(channel, move |request: Value, view: View| {
            let tools = tools.clone();
            async move { tools.all(channel.id(), command, request, view).await }
        })?;
    }
    Ok(())
}

/// `POST` and `PATCH /api/stack`, for the cluster frames.
pub fn register_routes(routes: &mut Routes, tools: &KubeTools) -> Result<(), DuplicateRoute> {
    let posting = tools.clone();
    routes.add(
        Method::POST,
        "/api/stack",
        Audience::Clusters,
        move |request, view, _| {
            let tools = posting.clone();
            Box::pin(async move { tools.post_stack(request, view).await })
        },
    )?;
    let patching = tools.clone();
    routes.add(
        Method::PATCH,
        "/api/stack",
        Audience::Clusters,
        move |request, view, _| {
            let tools = patching.clone();
            Box::pin(async move { tools.patch_stack(request, view).await })
        },
    )
}
