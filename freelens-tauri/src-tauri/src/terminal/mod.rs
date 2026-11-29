/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The terminals of `specs/005-terminal-pty`: the shells the core runs in ptys,
//! their tokens, their data on the channels of spec 002, and their life
//! (contracts/channels.md, research R2 to R6 and R12).

pub mod node;
pub mod session;
pub mod shell;
pub mod status;
pub mod tokens;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::catalog::Catalog;
use crate::cluster::Clusters;
use crate::foundation::paths::user_home;
use crate::foundation::shell_env::{self, Env};
use crate::kube_tools::KubeTools;
use crate::kube_tools::env::Tools;
use crate::kube_tools::proxy_kubeconfig::ProxyKubeconfig;
use crate::messaging::{
    ChannelError, Channels, DuplicateChannel, Log, MessageChannel, QueueEvent, RequestChannel,
    Sender, View,
};
use crate::stores::Stores;
use session::{Hooks, Session, Spawn};
use shell::{ClusterArgs, EnvCache};
use status::{KubectlStatus, Level, Reporter};
use tokens::Tokens;

pub const CLUSTER_SHELL_API: RequestChannel<(String, String), String> =
    RequestChannel::new("cluster:shell-api");
pub const STANDALONE_SHELL_API: RequestChannel<String, String> =
    RequestChannel::new("app:standalone-shell-api");
pub const OPEN: RequestChannel<OpenRequest, ()> = RequestChannel::new("terminal:open");
pub const CLIENT_MESSAGE: MessageChannel<ClientMessage> =
    MessageChannel::new("terminal:client-message");
pub const CLOSE: MessageChannel<CloseMessage> = MessageChannel::new("terminal:close");
pub const SERVER_MESSAGE: MessageChannel<Value> = MessageChannel::new("terminal:server-message");
pub const CLIPBOARD_WRITE: RequestChannel<String, ()> =
    RequestChannel::new("terminal:clipboard-write");
pub const CLIPBOARD_READ: RequestChannel<(), String> =
    RequestChannel::new("terminal:clipboard-read");

/// The scope of the terminals of the main window.
pub const STANDALONE: &str = "@standalone";
const INVALID: &str = "Invalid shell request";
/// Why a terminal's start stopped when its tab closed; never reported.
const CLOSED: &str = "the terminal closed";
/// How long a quit waits for the node terminals' pods to be deleted.
const QUIT_DELETE_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a quit waits for the shells to end before it kills what is left
/// of their process groups (research R12).
const QUIT_STOP_LIMIT: std::time::Duration = std::time::Duration::from_secs(1);
const QUIT_STOP_CHECK: std::time::Duration = std::time::Duration::from_millis(10);

/// `terminal:open`, with the names of the Electron build's socket query.
#[derive(Debug, Deserialize)]
pub struct OpenRequest {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub node: Option<String>,
    #[serde(rename = "shellToken")]
    pub shell_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ClientMessage {
    pub id: String,
    pub message: Value,
}

#[derive(Debug, Deserialize)]
pub struct CloseMessage {
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cluster,
    Node,
    Standalone,
}

/// One running terminal (data-model.md "Terminal").
pub struct Terminal {
    pub scope: String,
    pub id: String,
    pub kind: Kind,
    pub node: Option<String>,
    owner: Mutex<View>,
    session: Mutex<Option<Session>>,
    size: Mutex<(u16, u16)>,
    ended: AtomicBool,
    /// Told when the terminal ends, for a start that waits.
    closed: tokio::sync::Notify,
    /// A node terminal's pod, once its creation has settled
    /// (data-model.md `Terminal.pod`).
    pod: Mutex<Option<String>>,
}

impl Terminal {
    fn key(&self) -> String {
        format!("terminal:{}:{}", self.scope, self.id)
    }

    fn owner(&self) -> View {
        self.owner.lock().expect("the owner lock").clone()
    }
}

/// What a terminal's shell starts with.
pub struct Plan {
    pub program: String,
    pub args: Vec<String>,
    pub env: Env,
    pub cwd: PathBuf,
}

struct Inner {
    sender: Sender,
    clusters: Clusters,
    kube_tools: KubeTools,
    stores: Stores,
    catalog: Catalog,
    log: Log,
    version: String,
    tokens: Mutex<Tokens>,
    running: Mutex<HashMap<(String, String), Arc<Terminal>>>,
    environments: EnvCache,
}

/// The running terminals, shared by the channels, the disconnect and the quit.
#[derive(Clone)]
pub struct Terminals {
    inner: Arc<Inner>,
}

/// The scope of the terminals a view may open, with the kind its request names.
fn scope_of(view: &View, kind: Option<&str>) -> Option<(String, Kind)> {
    match (view, kind) {
        (View::Main, Some("standalone")) => Some((STANDALONE.into(), Kind::Standalone)),
        (View::Cluster(cluster), None) => Some((cluster.clone(), Kind::Cluster)),
        (View::Cluster(cluster), Some("node")) => Some((cluster.clone(), Kind::Node)),
        _ => None,
    }
}

/// The scope of the terminals a view owns.
fn own_scope(view: &View) -> String {
    match view {
        View::Main => STANDALONE.into(),
        View::Cluster(cluster) => cluster.clone(),
    }
}

impl Terminals {
    pub fn new(
        clusters: &Clusters,
        kube_tools: &KubeTools,
        stores: &Stores,
        catalog: &Catalog,
        sender: Sender,
        log: Log,
        version: &str,
    ) -> Self {
        let terminals = Self {
            inner: Arc::new(Inner {
                sender: sender.clone(),
                clusters: clusters.clone(),
                kube_tools: kube_tools.clone(),
                stores: stores.clone(),
                catalog: catalog.clone(),
                log,
                version: version.to_string(),
                tokens: Mutex::new(Tokens::default()),
                running: Mutex::new(HashMap::new()),
                environments: EnvCache::default(),
            }),
        };
        let reopening = terminals.clone();
        sender.on_queue_event(move |event| {
            if let QueueEvent::Reopened(view) = event {
                reopening.resend(view);
            }
        });
        // A cluster's disconnect, its removal included, ends its terminals.
        let ending = Arc::downgrade(&terminals.inner);
        clusters.on_disconnected(move |cluster| {
            if let Some(inner) = ending.upgrade() {
                Terminals { inner }.end_cluster(cluster);
            }
        });
        terminals
    }

    pub fn register(&self, channels: &mut Channels) -> Result<(), DuplicateChannel> {
        let minting = self.clone();
        channels.answer(STANDALONE_SHELL_API, move |id: String, view| {
            let answer = match view {
                View::Main => Ok(minting.mint(STANDALONE, &id, &view)),
                _ => Err(refusal(STANDALONE_SHELL_API.id())),
            };
            async move { answer }
        })?;
        let minting = self.clone();
        channels.answer(
            CLUSTER_SHELL_API,
            move |(cluster, id): (String, String), view| {
                let answer = match &view {
                    View::Cluster(own) if *own == cluster => Ok(minting.mint(&cluster, &id, &view)),
                    _ => Err(refusal(CLUSTER_SHELL_API.id())),
                };
                async move { answer }
            },
        )?;
        let opening = self.clone();
        channels.answer(OPEN, move |request: OpenRequest, view| {
            let answer = opening.open(request, view);
            async move { answer.map_err(ChannelError::from) }
        })?;
        let messaging = self.clone();
        channels.listen(CLIENT_MESSAGE, move |message: ClientMessage, view| {
            messaging.client_message(message, &view);
        });
        let closing = self.clone();
        channels.listen(CLOSE, move |message: CloseMessage, view| {
            if let Some(terminal) = closing.owned(&view, &message.id) {
                closing.end(&terminal);
            }
        });
        let writing = self.clone();
        channels.answer(CLIPBOARD_WRITE, move |text: String, view| {
            let allowed = writing.has_terminal(&view);
            async move {
                if !allowed {
                    return Err(ChannelError::from(clipboard_refusal(CLIPBOARD_WRITE.id())));
                }
                clipboard_write(&text).await.map_err(ChannelError::from)
            }
        })?;
        let reading = self.clone();
        channels.answer(CLIPBOARD_READ, move |(), view| {
            let allowed = reading.has_terminal(&view);
            async move {
                if !allowed {
                    return Err(ChannelError::from(clipboard_refusal(CLIPBOARD_READ.id())));
                }
                clipboard_read().await.map_err(ChannelError::from)
            }
        })
    }

    fn mint(&self, scope: &str, id: &str, view: &View) -> String {
        self.inner
            .tokens
            .lock()
            .expect("the tokens lock")
            .mint(scope, id, view)
    }

    /// Checks the token, then resumes a running terminal or starts a new one.
    fn open(&self, request: OpenRequest, view: View) -> Result<(), String> {
        let Some((scope, kind)) = scope_of(&view, request.kind.as_deref()) else {
            return Err(INVALID.into());
        };
        if kind == Kind::Node && request.node.as_deref().is_none_or(str::is_empty) {
            return Err(INVALID.into());
        }
        let token = request.shell_token.unwrap_or_default();
        let valid = self.inner.tokens.lock().expect("the tokens lock").check(
            &scope,
            &request.id,
            &view,
            &token,
        );
        if !valid {
            return Err(INVALID.into());
        }
        let key = (scope.clone(), request.id.clone());
        let existing = self
            .inner
            .running
            .lock()
            .expect("the terminals lock")
            .get(&key)
            .cloned();
        if let Some(terminal) = existing {
            *terminal.owner.lock().expect("the owner lock") = view;
            self.resume(&terminal);
            return Ok(());
        }
        let terminal = Arc::new(Terminal {
            scope,
            id: request.id,
            kind,
            node: request.node,
            owner: Mutex::new(view),
            session: Mutex::new(None),
            size: Mutex::new((session::INITIAL_COLS, session::INITIAL_ROWS)),
            ended: AtomicBool::new(false),
            closed: tokio::sync::Notify::new(),
            pod: Mutex::new(None),
        });
        self.inner
            .running
            .lock()
            .expect("the terminals lock")
            .insert(key, Arc::clone(&terminal));
        (self.inner.log)(&format!(
            "Terminal: opening {:?} terminal {} of {}",
            terminal.kind, terminal.id, terminal.scope
        ));
        let starting = self.clone();
        tokio::spawn(async move { starting.start(terminal).await });
        Ok(())
    }

    async fn start(&self, terminal: Arc<Terminal>) {
        let reporter = self.reporter(&terminal);
        let plan = match self.plan(&terminal, &reporter).await {
            Ok(plan) => plan,
            // A start that stopped for the close fails nothing.
            Err(_) if terminal.ended.load(Ordering::SeqCst) => return,
            Err(error) => {
                reporter.error(&format!("Failed to open the shell session: {error}"));
                self.delete_pod(&terminal);
                self.forget(&terminal);
                return;
            }
        };
        if terminal.ended.load(Ordering::SeqCst) {
            return;
        }
        let (cols, rows) = *terminal.size.lock().expect("the size lock");
        let output_to = Arc::clone(&terminal);
        let output_sender = self.inner.sender.clone();
        let waiting_for = Arc::clone(&terminal);
        let waiting_sender = self.inner.sender.clone();
        let exiting = self.clone();
        let exited = Arc::clone(&terminal);
        let spawned = Session::spawn(
            Spawn {
                program: plan.program,
                args: plan.args,
                env: plan.env,
                cwd: plan.cwd,
                cols,
                rows,
            },
            Hooks {
                output: Box::new(move |text| stdout(&output_sender, &output_to, &text)),
                waiting: Box::new(move || {
                    waiting_sender.appending_len(&waiting_for.owner(), &waiting_for.key())
                }),
                exited: Box::new(move |code| exiting.exited(&exited, code)),
            },
        );
        match spawned {
            Ok(session) => {
                let mut slot = terminal.session.lock().expect("the session lock");
                // A close that came before the session was stored ends it now;
                // one that comes later finds it here.
                if terminal.ended.load(Ordering::SeqCst) {
                    session.kill();
                }
                *slot = Some(session);
            }
            Err(error) => {
                reporter.error(&format!("Failed to open the shell session: {error}"));
                self.delete_pod(&terminal);
                self.forget(&terminal);
            }
        }
    }

    /// What the terminal's shell starts with (contracts/environment.md).
    async fn plan(&self, terminal: &Arc<Terminal>, reporter: &Reporter) -> Result<Plan, String> {
        match terminal.kind {
            Kind::Standalone => self.standalone_plan(reporter).await,
            Kind::Cluster => self.cluster_plan(terminal, reporter).await,
            Kind::Node => self.node_plan(terminal, reporter).await,
        }
    }

    async fn standalone_plan(&self, reporter: &Reporter) -> Result<Plan, String> {
        let preferences = self.inner.stores.preferences();
        let shell = shell_env::terminal_shell(&preferences);
        let tools = self.inner.kube_tools.without_cluster();
        let env = self
            .environment(
                &format!("{STANDALONE}:{shell}"),
                &shell,
                tools,
                None,
                preferences.https_proxy,
                reporter,
            )
            .await;
        let cwd = shell::working_directory(None, &env, &user_home());
        reporter.info("Starting shell ...");
        Ok(Plan {
            args: shell::standalone_args(&shell),
            program: shell,
            env: (*env).clone(),
            cwd,
        })
    }

    async fn cluster_plan(&self, terminal: &Terminal, reporter: &Reporter) -> Result<Plan, String> {
        let id = &terminal.scope;
        let kube_tools = &self.inner.kube_tools;
        reporter.info("Starting cluster proxy ...");
        let access = kube_tools.proxy_kubeconfig(id).await?;
        let kubectl = kube_tools.kubectl(id);
        let version = kubectl.version().to_string();
        reporter.info(&format!("Checking kubectl v{version} ..."));
        let status = KubectlStatus::new(&version, reporter);
        let tools = kube_tools.for_cluster(id, &status.progress).await;
        status.done();
        let tools = tools?;
        let init_dir = match shell::write_init_scripts(
            kubectl.dir(),
            &tools.path_prefix,
            &tools.path_suffix,
        ) {
            Ok(dir) => Some(dir),
            Err(error) => {
                (self.inner.log)(&format!(
                    "Terminal: failed to write the shell init scripts for kubectl v{version}: {error}"
                ));
                reporter.error(&format!(
                    "Failed to write the shell init scripts for kubectl v{version} ({error}) - starting the shell without them"
                ));
                None
            }
        };
        let preference = |name: &str| self.preference(id, name);
        let shell = shell_env::terminal_shell(&self.inner.stores.preferences());
        let mut env = (*self
            .environment(
                &format!("{id}:{shell}"),
                &shell,
                tools.clone(),
                Some(access.clone()),
                preference("httpsProxy"),
                reporter,
            )
            .await)
            .clone();
        if let Some(dir) = &init_dir {
            shell::add_zsh_vars(&mut env, dir);
        }
        let args = shell::cluster_args(
            &shell,
            &ClusterArgs {
                init_dir: init_dir.as_deref(),
                path_prefix: &tools.path_prefix,
                path_suffix: &tools.path_suffix,
                kubeconfig: &access.kubeconfig,
                cache: &access.cache,
            },
        );
        let cwd =
            shell::working_directory(preference("terminalCWD").as_deref(), &env, &user_home());
        reporter.info("Starting shell ...");
        Ok(Plan {
            program: shell,
            args,
            env,
            cwd,
        })
    }

    /// A cluster's own preference, from its entry of the cluster store; an
    /// empty one is none.
    fn preference(&self, id: &str, name: &str) -> Option<String> {
        self.inner
            .catalog
            .store_entry(id)
            .and_then(|entry| {
                entry
                    .get("preferences")?
                    .get(name)?
                    .as_str()
                    .map(str::to_string)
            })
            .filter(|value| !value.is_empty())
    }

    /// A node terminal (contracts/node-shell.md): the cluster's proxy and
    /// kubectl, the pod, its wait, then `kubectl attach` in the environment of
    /// a cluster terminal.
    async fn node_plan(
        &self,
        terminal: &Arc<Terminal>,
        reporter: &Reporter,
    ) -> Result<Plan, String> {
        let id = &terminal.scope;
        let kube_tools = &self.inner.kube_tools;
        reporter.info("Starting cluster proxy ...");
        let access = kube_tools.proxy_kubeconfig(id).await?;
        let version = kube_tools.kubectl(id).version().to_string();
        reporter.info(&format!("Checking kubectl v{version} ..."));
        let status = KubectlStatus::new(&version, reporter);
        let tools = kube_tools.for_cluster(id, &status.progress).await;
        status.done();
        let tools = tools?;
        if terminal.ended.load(Ordering::SeqCst) {
            return Err(CLOSED.into());
        }
        reporter.info("Creating node shell pod ...");
        let pod = match self.start_pod(terminal, reporter).await {
            Ok(pod) => pod,
            Err(error) => {
                self.delete_pod(terminal);
                if terminal.ended.load(Ordering::SeqCst) {
                    return Err(CLOSED.into());
                }
                reporter.error(&format!("Error occurred: {error}"));
                return Err("failed to create node pod".into());
            }
        };
        let shell = shell_env::terminal_shell(&self.inner.stores.preferences());
        let env = (*self
            .environment(
                &format!("{id}:{shell}"),
                &shell,
                tools.clone(),
                Some(access.clone()),
                self.preference(id, "httpsProxy"),
                reporter,
            )
            .await)
            .clone();
        let cwd = shell::working_directory(None, &env, &user_home());
        reporter.info("Starting shell ...");
        // `--cache-dir` as the Electron build passes it, for a kubectl that
        // predates `KUBECACHEDIR`.
        let args = [
            "--cache-dir".into(),
            access.cache.to_string_lossy().into_owned(),
            "attach".into(),
            "-q".into(),
            "-i".into(),
            "-t".into(),
            "-n".into(),
            "kube-system".into(),
            pod,
        ];
        Ok(Plan {
            program: tools.kubectl.to_string_lossy().into_owned(),
            args: args.into(),
            env,
            cwd,
        })
    }

    /// Creates the node terminal's pod and waits for it to run; gives its
    /// name. The pod is the terminal's once its creation has settled, so that
    /// its end deletes it.
    async fn start_pod(
        &self,
        terminal: &Arc<Terminal>,
        reporter: &Reporter,
    ) -> Result<String, String> {
        let id = &terminal.scope;
        let node = terminal.node.clone().unwrap_or_default();
        let client = self
            .inner
            .clusters
            .client(id)
            .await
            .map_err(|error| node::message_of(&error))?;
        let os = node::node_os(&client, &node).await?;
        let name = format!("node-shell-{}", uuid::Uuid::new_v4());
        let pod = node::pod(
            &name,
            &node,
            &os,
            self.preference(id, "nodeShellImage").as_deref(),
            self.preference(id, "imagePullSecret").as_deref(),
            &self.inner.log,
        );
        // Closed while the node was looked up: nothing was asked for.
        if terminal.ended.load(Ordering::SeqCst) {
            return Err(CLOSED.into());
        }
        let created = node::create(&client, &pod).await;
        {
            let mut slot = terminal.pod.lock().expect("the pod lock");
            // A creation that failed may still have left a pod.
            *slot = Some(name.clone());
        }
        if terminal.ended.load(Ordering::SeqCst) {
            return Err(CLOSED.into());
        }
        created?;
        reporter.info("Waiting for the node shell pod ...");
        tokio::select! {
            waited = node::wait_running(&client, &name) => waited.map(|()| name),
            () = terminal.closed.notified() => Err(CLOSED.into()),
        }
    }

    /// The composed environment of `key`: cached, and refreshed in the
    /// background, once read (`getCachedShellEnv`).
    async fn environment(
        &self,
        key: &str,
        shell: &str,
        tools: Tools,
        access: Option<ProxyKubeconfig>,
        https_proxy: Option<String>,
        reporter: &Reporter,
    ) -> Arc<Env> {
        let compose = {
            let terminals = self.clone();
            let shell = shell.to_string();
            let reporter = reporter.clone();
            move |report: bool| {
                let terminals = terminals.clone();
                let shell = shell.clone();
                let tools = tools.clone();
                let access = access.clone();
                let https_proxy = https_proxy.clone();
                let reporter = reporter.clone();
                async move {
                    if report {
                        reporter.info("Resolving shell environment ...");
                    }
                    let login = terminals
                        .inner
                        .clusters
                        .shell()
                        .login_environment(&shell)
                        .await;
                    if report && let Some(error) = &login.error {
                        reporter.error(error);
                    }
                    let mut env = terminals.inner.kube_tools.environment(
                        &login.vars,
                        &tools,
                        access.as_ref(),
                        https_proxy.as_deref(),
                    );
                    shell::add_terminal_vars(&mut env, &shell, &terminals.inner.version);
                    Arc::new(env)
                }
            }
        };
        if let Some(env) = self.inner.environments.get(key) {
            let refreshing = self.clone();
            let key = key.to_string();
            tokio::spawn(async move {
                let env = compose(false).await;
                refreshing.inner.environments.set(&key, env);
            });
            return env;
        }
        let env = compose(true).await;
        self.inner.environments.set(key, Arc::clone(&env));
        env
    }

    fn reporter(&self, terminal: &Arc<Terminal>) -> Reporter {
        let sender = self.inner.sender.clone();
        let terminal = Arc::clone(terminal);
        Reporter::new(Arc::new(move |level: Level, message: String| {
            sender.send_after(
                &terminal.owner(),
                SERVER_MESSAGE,
                &terminal.key(),
                &json!({
                    "id": terminal.id,
                    "type": "status",
                    "data": {"message": message, "level": level.name()},
                }),
            );
        }))
    }

    /// `connected`, then the last output, to the terminal's owner.
    fn resume(&self, terminal: &Terminal) {
        let owner = terminal.owner();
        self.inner.sender.send_after(
            &owner,
            SERVER_MESSAGE,
            &terminal.key(),
            &json!({"id": terminal.id, "type": "connected"}),
        );
        let last = terminal
            .session
            .lock()
            .expect("the session lock")
            .as_ref()
            .map(Session::last_output)
            .unwrap_or_default();
        if !last.is_empty() {
            stdout(&self.inner.sender, terminal, &last);
        }
    }

    /// A view whose queue reopened lost what waited for it.
    fn resend(&self, view: &View) {
        let owned: Vec<_> = self
            .inner
            .running
            .lock()
            .expect("the terminals lock")
            .values()
            .filter(|terminal| terminal.owner() == *view)
            .cloned()
            .collect();
        for terminal in owned {
            self.resume(&terminal);
        }
    }

    fn client_message(&self, message: ClientMessage, view: &View) {
        let Some(terminal) = self.owned(view, &message.id) else {
            return;
        };
        let session = terminal.session.lock().expect("the session lock");
        match message.message["type"].as_str() {
            Some("stdin") => {
                if let (Some(session), Some(data)) =
                    (session.as_ref(), message.message["data"].as_str())
                {
                    session.write(data);
                }
            }
            Some("resize") => {
                let dimension = |name: &str| {
                    message.message["data"][name]
                        .as_u64()
                        .and_then(|value| u16::try_from(value).ok())
                        .filter(|value| *value > 0)
                };
                if let (Some(cols), Some(rows)) = (dimension("width"), dimension("height")) {
                    *terminal.size.lock().expect("the size lock") = (cols, rows);
                    if let Some(session) = session.as_ref() {
                        session.resize(cols, rows);
                    }
                }
            }
            _ => {}
        }
    }

    /// The running terminal `id` of the view's own scope, if the view owns it.
    fn owned(&self, view: &View, id: &str) -> Option<Arc<Terminal>> {
        let terminal = self
            .inner
            .running
            .lock()
            .expect("the terminals lock")
            .get(&(own_scope(view), id.to_string()))
            .cloned()?;
        (terminal.owner() == *view).then_some(terminal)
    }

    fn has_terminal(&self, view: &View) -> bool {
        self.inner
            .running
            .lock()
            .expect("the terminals lock")
            .values()
            .any(|terminal| terminal.owner() == *view)
    }

    /// Ends a terminal with `SIGHUP` and forgets it.
    fn end(&self, terminal: &Arc<Terminal>) {
        terminal.ended.store(true, Ordering::SeqCst);
        terminal.closed.notify_one();
        if let Some(session) = &*terminal.session.lock().expect("the session lock") {
            session.kill();
        }
        self.delete_pod(terminal);
        self.forget(terminal);
    }

    /// Deletes a node terminal's pod, if its creation has settled, in the
    /// background; calls `done` once it is deleted or its deletion failed.
    fn delete_pod_then(&self, terminal: &Terminal, done: impl FnOnce() + Send + 'static) -> bool {
        let Some(pod) = terminal.pod.lock().expect("the pod lock").take() else {
            return false;
        };
        let clusters = self.inner.clusters.clone();
        let cluster = terminal.scope.clone();
        let log = Arc::clone(&self.inner.log);
        // The async runtime of Tauri, which a quit outside any task reaches too.
        tauri::async_runtime::spawn(async move {
            node::delete(&clusters, &cluster, &pod, &log).await;
            done();
        });
        true
    }

    fn delete_pod(&self, terminal: &Terminal) {
        self.delete_pod_then(terminal, || {});
    }

    fn exited(&self, terminal: &Arc<Terminal>, code: u32) {
        stdout(
            &self.inner.sender,
            terminal,
            &format!("\n\u{1b}[0m\u{1b}[1m[Process exited with code {code}]"),
        );
        (self.inner.log)(&format!(
            "Terminal: {} of {} exited with code {code}",
            terminal.id, terminal.scope
        ));
        self.delete_pod(terminal);
        self.forget(terminal);
    }

    /// Removes the terminal from the running ones, if it is still the one
    /// running under its key.
    fn forget(&self, terminal: &Arc<Terminal>) {
        let mut running = self.inner.running.lock().expect("the terminals lock");
        let key = (terminal.scope.clone(), terminal.id.clone());
        if running
            .get(&key)
            .is_some_and(|current| Arc::ptr_eq(current, terminal))
        {
            running.remove(&key);
        }
    }

    /// Ends the terminals of a cluster that disconnected or left the catalog.
    pub fn end_cluster(&self, cluster: &str) {
        let ending: Vec<_> = self
            .inner
            .running
            .lock()
            .expect("the terminals lock")
            .values()
            .filter(|terminal| terminal.scope == cluster)
            .cloned()
            .collect();
        for terminal in ending {
            self.end(&terminal);
        }
    }

    /// At quit: `SIGTERM` and `SIGHUP` to every shell, and `SIGKILL` to the
    /// process group of each one still running after [`QUIT_STOP_LIMIT`];
    /// every node terminal's pod deleted, waiting at most
    /// [`QUIT_DELETE_LIMIT`] for the deletions.
    pub fn stop_all(&self) {
        let started = std::time::Instant::now();
        let all: Vec<_> = self
            .inner
            .running
            .lock()
            .expect("the terminals lock")
            .drain()
            .map(|(_, terminal)| terminal)
            .collect();
        let (deleted, deletions) = std::sync::mpsc::channel();
        let mut pending = 0;
        for terminal in &all {
            terminal.ended.store(true, Ordering::SeqCst);
            terminal.closed.notify_one();
            if let Some(session) = &*terminal.session.lock().expect("the session lock") {
                session.stop();
            }
            let deleted = deleted.clone();
            if self.delete_pod_then(terminal, move || {
                let _ = deleted.send(());
            }) {
                pending += 1;
            }
        }
        let running = |terminal: &Arc<Terminal>| {
            terminal
                .session
                .lock()
                .expect("the session lock")
                .as_ref()
                .is_some_and(|session| !session.has_exited())
        };
        let stop_deadline = started + QUIT_STOP_LIMIT;
        while all.iter().any(running) && std::time::Instant::now() < stop_deadline {
            std::thread::sleep(QUIT_STOP_CHECK);
        }
        for terminal in &all {
            if let Some(session) = &*terminal.session.lock().expect("the session lock") {
                session.kill_group();
            }
        }
        let deadline = started + QUIT_DELETE_LIMIT;
        for _ in 0..pending {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if deletions.recv_timeout(left).is_err() {
                (self.inner.log)("Terminal: gave up waiting for the node shell pods' deletion");
                break;
            }
        }
    }

    /// The pids of the running shells, for the tests of their end.
    pub fn pids(&self) -> Vec<u32> {
        self.inner
            .running
            .lock()
            .expect("the terminals lock")
            .values()
            .filter_map(|terminal| {
                terminal
                    .session
                    .lock()
                    .expect("the session lock")
                    .as_ref()
                    .and_then(Session::pid)
            })
            .collect()
    }
}

fn stdout(sender: &Sender, terminal: &Terminal, text: &str) {
    sender.send_appending_to(
        &terminal.owner(),
        SERVER_MESSAGE,
        &terminal.key(),
        &json!({"id": terminal.id, "type": "stdout", "text": text}),
    );
}

fn refusal(channel: &str) -> ChannelError {
    ChannelError::from(format!(
        "{channel} is answered only for the sending view's own terminals"
    ))
}

fn clipboard_refusal(channel: &str) -> String {
    format!("{channel} is answered only for a view with a running terminal")
}

async fn clipboard_write(text: &str) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::new("/usr/bin/pbcopy")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut stdin = child.stdin.take().expect("a piped stdin");
    stdin
        .write_all(text.as_bytes())
        .await
        .map_err(|error| error.to_string())?;
    drop(stdin);
    child.wait().await.map_err(|error| error.to_string())?;
    Ok(())
}

async fn clipboard_read() -> Result<String, String> {
    let output = tokio::process::Command::new("/usr/bin/pbpaste")
        .output()
        .await
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
