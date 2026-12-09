//! Who hosts, at launch and when the host leaves
//! (`docs/HEBERGEMENT-AUTOMATIQUE.md`, « Déroulé au lancement » and
//! « Changement d'hôte »).
//!
//! The rules are [`fancy_hosting::election::decide`]; [`run`] applies them:
//! probe the group's address, then connect, host, wait and try again, or wait
//! for someone to host. The connection itself is the page's: the election
//! parks a [`ConnectRequest`] and nudges the page ([`CONNECT_EVENT`]), which
//! dials through its normal connect path - saved password, certificate check,
//! auto-reconnect - so none of that is duplicated here.
//!
//! One run at a time: [`ElectionState::restart`] cancels the previous run and
//! waits for it to end before starting the next, and a lost connection to the
//! group only starts a run when none is going
//! ([`ElectionState::trigger_if_idle`]). Runs are cancelled at their waits and
//! probes, never in the middle of starting the server.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex as StdMutex, PoisonError};
use std::time::Duration;

use fancy_hosting::election::{self, Decision};
use fancy_hosting::{MUMBLE_PORT, Mode};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Listener, Manager};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::app_store;
use super::identity::{self, DEFAULT_IDENTITY};
use super::saved_server::{self, GroupLogin, LOCAL_HOST};
use crate::commands::hosting::{self, CommandError, HostingState};
use crate::state::{AppState, ConnectionStatus, SessionMeta};

/// Emitted with an [`ElectionStatus`] whenever the election moves.
pub(super) const STATUS_EVENT: &str = "group-status";
/// Emitted (without payload) when a [`ConnectRequest`] is waiting for the
/// page; it collects it with `group_take_connect_request`.
pub(super) const CONNECT_EVENT: &str = "group-connect-request";

/// Where the election stands, for the « Groupe » screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    /// Nothing ran yet.
    Idle,
    /// No group file, or one that cannot be read: nothing to elect.
    NoGroup,
    /// The group exists but this app has no login for it yet: the screen
    /// asks for a name (`group_join`).
    NeedsJoin,
    /// Checking whether someone hosts.
    Probing,
    /// A backup waiting for its turn before checking again.
    Waiting,
    /// Starting to host.
    Starting,
    /// This computer hosts.
    Hosting,
    /// Someone else hosts: the app connects to them.
    OtherHost,
    /// Nobody hosts and this computer will not do it automatically (not in
    /// the host list, switch off, or hosting failed): checking again later.
    Nobody,
}

/// What the « Groupe » screen shows. Carries no secret.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ElectionStatus {
    pub(super) phase: Phase,
    /// While hosting: how the group reaches this computer.
    mode: Option<Mode>,
    /// While waiting: for how long, in milliseconds.
    wait_ms: Option<u64>,
    /// Why automatic hosting failed, when it did.
    error: Option<CommandError>,
    /// This member's rank in the host list (0 = primary host).
    rank: Option<usize>,
    /// Whether this computer may start hosting by itself right now.
    auto_host: bool,
}

impl ElectionStatus {
    fn new(phase: Phase, rank: Option<usize>, auto_host: bool) -> Self {
        Self {
            phase,
            mode: None,
            wait_ms: None,
            error: None,
            rank,
            auto_host,
        }
    }
}

/// A connection the page should make. Carries no password: the page finds it
/// in its saved passwords, under `group_host`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConnectRequest {
    /// What to dial: the group's address, or `127.0.0.1` when hosting.
    pub(super) host: String,
    pub(super) port: u16,
    /// The group's address, under which its password is saved.
    pub(super) group_host: String,
    /// Whether this is this computer's own server.
    pub(super) local: bool,
    pub(super) username: String,
    pub(super) cert_label: Option<String>,
}

/// What a run needs to know, read fresh at its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Params {
    /// `<sous-domaine>.duckdns.org`.
    pub hostname: String,
    /// This member's rank in the host list.
    pub rank: Option<usize>,
    /// The switch is on and hosting was not stopped by hand.
    pub auto_host: bool,
    /// How the app logs in to the group's server.
    pub login: GroupLogin,
}

/// The group as a run finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Setup {
    /// No group: nothing to do.
    NoGroup,
    /// A group, but no login for it yet.
    NeedsJoin { rank: Option<usize> },
    /// Ready to elect.
    Ready(Params),
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ended {
    NoGroup,
    NeedsJoin,
    /// This computer hosts; the page was asked to connect to it.
    Hosting,
    /// Someone else hosts; the page was asked to connect to them.
    Connecting,
    Cancelled,
}

/// The outside world of a run, so it can be tested with fakes.
pub(super) trait Env: Sync {
    /// The group, the login and the switch.
    fn setup(&self) -> impl Future<Output = Setup> + Send;
    /// Whether the group's server answers at `host`.
    fn probe(&self, host: &str) -> impl Future<Output = bool> + Send;
    /// Wait.
    fn sleep(&self, duration: Duration) -> impl Future<Output = ()> + Send;
    /// The mode if this computer already hosts.
    fn hosting_mode(&self) -> impl Future<Output = Option<Mode>> + Send;
    /// Start hosting.
    fn start_hosting(&self) -> impl Future<Output = Result<Mode, CommandError>> + Send;
    /// A random jitter for backups, in milliseconds.
    fn jitter_ms(&self) -> u64;
    /// Tell the screen.
    fn publish(&self, status: ElectionStatus);
    /// Ask the page to connect.
    fn request_connect(&self, request: ConnectRequest);
}

fn request_for(params: &Params, local: bool) -> ConnectRequest {
    ConnectRequest {
        host: if local {
            LOCAL_HOST.to_owned()
        } else {
            params.hostname.clone()
        },
        port: MUMBLE_PORT,
        group_host: params.hostname.clone(),
        local,
        username: params.login.username.clone(),
        cert_label: params.login.cert_label.clone(),
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Wait, unless cancelled first: `false` if cancelled.
async fn sleep_or_cancel<E: Env>(env: &E, cancel: &CancellationToken, wait: Duration) -> bool {
    tokio::select! {
        () = cancel.cancelled() => false,
        () = env.sleep(wait) => true,
    }
}

/// One election, from the group file to a connection request.
pub(super) async fn run<E: Env>(env: &E, cancel: &CancellationToken) -> Ended {
    let params = match env.setup().await {
        Setup::NoGroup => {
            env.publish(ElectionStatus::new(Phase::NoGroup, None, false));
            return Ended::NoGroup;
        }
        Setup::NeedsJoin { rank } => {
            env.publish(ElectionStatus::new(Phase::NeedsJoin, rank, false));
            return Ended::NeedsJoin;
        }
        Setup::Ready(params) => params,
    };
    let mut may_host = params.auto_host && params.rank.is_some();
    let mut attempt = 0_u32;
    let mut failure: Option<CommandError> = None;
    loop {
        if cancel.is_cancelled() {
            return Ended::Cancelled;
        }
        let my_rank = params.rank;
        let status = move |phase| ElectionStatus::new(phase, my_rank, may_host);
        if let Some(mode) = env.hosting_mode().await {
            env.publish(ElectionStatus {
                mode: Some(mode),
                ..status(Phase::Hosting)
            });
            env.request_connect(request_for(&params, true));
            return Ended::Hosting;
        }
        env.publish(ElectionStatus {
            error: failure.clone(),
            ..status(Phase::Probing)
        });
        let reachable = tokio::select! {
            () = cancel.cancelled() => return Ended::Cancelled,
            reachable = env.probe(&params.hostname) => reachable,
        };
        let rank = if may_host { params.rank } else { None };
        match election::decide(rank, reachable, attempt, env.jitter_ms()) {
            Decision::Connect => {
                env.publish(status(Phase::OtherHost));
                env.request_connect(request_for(&params, false));
                return Ended::Connecting;
            }
            Decision::HostNow => {
                env.publish(status(Phase::Starting));
                match env.start_hosting().await {
                    Ok(mode) => {
                        env.publish(ElectionStatus {
                            mode: Some(mode),
                            ..status(Phase::Hosting)
                        });
                        env.request_connect(request_for(&params, true));
                        return Ended::Hosting;
                    }
                    Err(e) => {
                        tracing::warn!(
                            "automatic hosting failed ({}): waiting for another host",
                            e.code()
                        );
                        failure = Some(e);
                        may_host = false;
                    }
                }
            }
            Decision::WaitThenRetry(wait) => {
                env.publish(ElectionStatus {
                    wait_ms: Some(millis(wait)),
                    ..status(Phase::Waiting)
                });
                if !sleep_or_cancel(env, cancel, wait).await {
                    return Ended::Cancelled;
                }
                attempt = attempt.saturating_add(1);
            }
            Decision::WaitForSomeoneToHost => {
                env.publish(ElectionStatus {
                    wait_ms: Some(millis(election::NON_HOST_RETRY)),
                    error: failure.clone(),
                    ..status(Phase::Nobody)
                });
                if !sleep_or_cancel(env, cancel, election::NON_HOST_RETRY).await {
                    return Ended::Cancelled;
                }
            }
        }
    }
}

/// Whether `host:port` is the group's server, under its name or as this
/// computer's own.
pub(super) fn is_group_address(host: &str, port: u16, group_host: &str) -> bool {
    let host = host.trim();
    port == MUMBLE_PORT && (host.eq_ignore_ascii_case(group_host) || host == LOCAL_HOST)
}

/// Whether a session to `host:port` is already connected or connecting.
fn session_busy(sessions: &[SessionMeta], host: &str, port: u16) -> bool {
    sessions.iter().any(|s| {
        s.port == port
            && s.host.trim().eq_ignore_ascii_case(host)
            && s.status != ConnectionStatus::Disconnected
    })
}

/// The running election, if any.
#[derive(Debug)]
struct Run {
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

/// Holds at most one run. Every change goes through its lock, and a run is
/// only replaced once the previous one has ended, so two runs never overlap.
#[derive(Debug, Default)]
struct RunSlot(Mutex<Option<Run>>);

impl RunSlot {
    /// Cancel the current run, wait for it to end, then start `start`.
    async fn replace(&self, start: impl FnOnce(CancellationToken) -> JoinHandle<()>) {
        let mut slot = self.0.lock().await;
        if let Some(old) = slot.take() {
            finish(old).await;
        }
        *slot = Some(launch(start));
    }

    /// Start `start` unless a run is going; whether it was started.
    async fn start_if_idle(&self, start: impl FnOnce(CancellationToken) -> JoinHandle<()>) -> bool {
        let mut slot = self.0.lock().await;
        if slot.as_ref().is_some_and(|run| !run.task.is_finished()) {
            return false;
        }
        *slot = Some(launch(start));
        true
    }

    /// Cancel the current run and wait for it to end.
    async fn stop(&self) {
        let old = self.0.lock().await.take();
        if let Some(old) = old {
            finish(old).await;
        }
    }
}

fn launch(start: impl FnOnce(CancellationToken) -> JoinHandle<()>) -> Run {
    let cancel = CancellationToken::new();
    let task = start(cancel.clone());
    Run { cancel, task }
}

async fn finish(run: Run) {
    run.cancel.cancel();
    if let Err(e) = run.task.await {
        tracing::warn!("the previous election ended abnormally: {e}");
    }
}

/// The election's state, managed by Tauri.
#[derive(Debug, Default)]
pub(crate) struct ElectionState {
    run: RunSlot,
    status: StdMutex<Option<ElectionStatus>>,
    pending: StdMutex<Option<ConnectRequest>>,
    /// Set by « Arrêter d'héberger »: no automatic hosting until the user
    /// asks for it again (or restarts the app).
    hosting_paused: AtomicBool,
}

impl ElectionState {
    /// Cancel the current run, wait for it, and start a new one.
    pub(super) async fn restart(&self, app: &tauri::AppHandle) {
        self.run.replace(|cancel| spawn_run(app, cancel)).await;
    }

    /// Start a run unless one is going.
    pub(super) async fn trigger_if_idle(&self, app: &tauri::AppHandle) {
        let _started = self
            .run
            .start_if_idle(|cancel| spawn_run(app, cancel))
            .await;
    }

    /// Cancel the current run and wait for it to end.
    pub(super) async fn stop_run(&self) {
        self.run.stop().await;
    }

    /// The last status published.
    pub(super) fn status(&self) -> ElectionStatus {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| ElectionStatus::new(Phase::Idle, None, false))
    }

    fn publish(&self, app: &tauri::AppHandle, status: ElectionStatus) {
        tracing::debug!(phase = ?status.phase, "group election");
        if let Err(e) = app.emit(STATUS_EVENT, &status) {
            tracing::debug!("could not emit the election status: {e}");
        }
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = Some(status);
    }

    fn request_connect(&self, app: &tauri::AppHandle, request: ConnectRequest) {
        if let Some(state) = app.try_state::<AppState>()
            && session_busy(&state.registry.list_meta(), &request.host, request.port)
        {
            tracing::debug!("already connected or connecting to the group's server");
            return;
        }
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = Some(request);
        if let Err(e) = app.emit(CONNECT_EVENT, ()) {
            tracing::debug!("could not nudge the page to connect: {e}");
        }
    }

    /// The waiting connection request, taken: each is acted on once.
    pub(super) fn take_request(&self) -> Option<ConnectRequest> {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Pause (or resume) automatic hosting for this run of the app.
    pub(super) fn set_hosting_paused(&self, paused: bool) {
        self.hosting_paused.store(paused, Ordering::Relaxed);
    }

    fn hosting_paused(&self) -> bool {
        self.hosting_paused.load(Ordering::Relaxed)
    }
}

fn spawn_run(app: &tauri::AppHandle, cancel: CancellationToken) -> JoinHandle<()> {
    let env = TauriEnv { app: app.clone() };
    tokio::spawn(async move {
        let ended = run(&env, &cancel).await;
        tracing::info!(?ended, "group election finished");
    })
}

/// The real world: the group file, the saved servers, the network, the
/// hosting session and the page.
struct TauriEnv {
    app: tauri::AppHandle,
}

impl Env for TauriEnv {
    async fn setup(&self) -> Setup {
        setup_for(&self.app)
    }

    async fn probe(&self, host: &str) -> bool {
        election::probe_reachable(host, MUMBLE_PORT, election::PROBE_TIMEOUT).await
    }

    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }

    async fn hosting_mode(&self) -> Option<Mode> {
        match self.app.try_state::<HostingState>() {
            Some(hosting) => hosting.alive_mode().await,
            None => None,
        }
    }

    async fn start_hosting(&self) -> Result<Mode, CommandError> {
        start_hosting(&self.app).await
    }

    fn jitter_ms(&self) -> u64 {
        election::random_jitter_ms()
    }

    fn publish(&self, status: ElectionStatus) {
        if let Some(state) = self.app.try_state::<ElectionState>() {
            state.publish(&self.app, status);
        }
    }

    fn request_connect(&self, request: ConnectRequest) {
        if let Some(state) = self.app.try_state::<ElectionState>() {
            state.request_connect(&self.app, request);
        }
    }
}

/// The identity this app uses for the group: the saved login's, or the
/// default one before there is a login.
pub(super) fn identity_label(login: Option<&GroupLogin>) -> Option<&str> {
    match login {
        Some(login) => login.cert_label.as_deref(),
        None => Some(DEFAULT_IDENTITY),
    }
}

fn setup_for(app: &tauri::AppHandle) -> Setup {
    let Ok(dir) = hosting::data_dir(app) else {
        return Setup::NoGroup;
    };
    let config = match hosting::load_group(&dir) {
        Ok(Some(config)) => config,
        Ok(None) => return Setup::NoGroup,
        Err(e) => {
            tracing::warn!("groupe.json cannot be used ({}): no election", e.code());
            return Setup::NoGroup;
        }
    };
    let hostname = config.hostname();
    let login = app_store::group_login(app, &hostname, MUMBLE_PORT);
    let rank = identity_label(login.as_ref())
        .and_then(|label| identity::identity_hash(&dir, label))
        .and_then(|hash| config.rank_of(&hash));
    let Some(login) = login else {
        return Setup::NeedsJoin { rank };
    };
    let paused = app
        .try_state::<ElectionState>()
        .is_some_and(|state| state.hosting_paused());
    Setup::Ready(Params {
        hostname,
        rank,
        auto_host: app_store::auto_host_preference(app) && !paused,
        login,
    })
}

/// Host, then trust the group's certificate on `127.0.0.1` too, which is where
/// the app connects to its own server.
pub(super) async fn start_hosting(app: &tauri::AppHandle) -> Result<Mode, CommandError> {
    let hosting = app
        .try_state::<HostingState>()
        .ok_or_else(|| CommandError::new("hosting_unavailable", "hosting is not available"))?;
    let mode = hosting.start_if_needed(app).await?;
    if let Err(e) = pin_local(app) {
        tracing::warn!("could not trust the group's certificate on {LOCAL_HOST}: {e}");
    }
    Ok(mode)
}

fn pin_local(app: &tauri::AppHandle) -> Result<(), String> {
    let dir = hosting::data_dir(app).map_err(|e| e.code().to_owned())?;
    let config = hosting::load_group(&dir)
        .map_err(|e| e.code().to_owned())?
        .ok_or_else(|| "no group".to_owned())?;
    let fingerprint = config
        .server_cert_sha256()
        .map_err(|e| e.code().to_owned())?;
    saved_server::pin(
        &crate::known_servers(app)?,
        LOCAL_HOST,
        MUMBLE_PORT,
        &fingerprint,
    )
}

/// The `server-disconnected` payload (`state::types::DisconnectedPayload`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Disconnected {
    server_id: Option<String>,
    /// `None` when the user disconnected on purpose.
    reason: Option<String>,
}

/// Run the election again when the connection to the group's server is lost
/// (the host left). A disconnect the user asked for does not count.
pub(super) fn listen_for_lost_connections(app: &tauri::AppHandle) {
    let handle = app.clone();
    let _listener = app.listen("server-disconnected", move |event| {
        let Ok(payload) = serde_json::from_str::<Disconnected>(event.payload()) else {
            return;
        };
        let (Some(server_id), Some(_reason)) = (payload.server_id, payload.reason) else {
            return;
        };
        let app = handle.clone();
        let _task = tauri::async_runtime::spawn(async move {
            on_connection_lost(&app, &server_id).await;
        });
    });
}

async fn on_connection_lost(app: &tauri::AppHandle, server_id: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Some(meta) = state
        .registry
        .list_meta()
        .into_iter()
        .find(|meta| meta.id.to_string() == server_id)
    else {
        return;
    };
    let Ok(dir) = hosting::data_dir(app) else {
        return;
    };
    let Ok(Some(config)) = hosting::load_group(&dir) else {
        return;
    };
    if !is_group_address(&meta.host, meta.port, &config.hostname()) {
        return;
    }
    tracing::info!("connection to the group's server lost: running the election again");
    if let Some(election) = app.try_state::<ElectionState>() {
        election.trigger_if_idle(app).await;
    }
}

/// Start the election once the app is up.
pub(super) fn start_at_launch(app: &tauri::AppHandle) {
    let app = app.clone();
    let _task = tauri::async_runtime::spawn(async move {
        if let Some(election) = app.try_state::<ElectionState>() {
            election.restart(&app).await;
        }
    });
}

#[cfg(test)]
mod tests;
