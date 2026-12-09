//! "Whoever launches the app hosts" (`docs/HEBERGEMENT-AUTOMATIQUE.md`):
//! commands over the `fancy-hosting` crate. Desktop only.
//!
//! The group file `groupe.json` lives in the application data folder and
//! holds secrets (DuckDNS token, server password, server key). Its content is
//! never logged and never sent to the webview: the page only ever sees a
//! [`GroupSummary`].
//!
//! Errors reach the page as [`CommandError`], whose `code` is stable so the UI
//! can translate it (`password_missing`, `server_not_found`, `upnp_refused`,
//! `shared_ip`, `duckdns_failed`, ...).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fancy_hosting::group::{GROUP_FILE_NAME, GroupConfig, GroupError, HostEntry};
use fancy_hosting::upnp::IgdMapper;
use fancy_hosting::{HostingError, HostingPaths, HostingSession, Mode};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

/// Folder for the server's files, inside the application data folder.
const HOSTING_DIR: &str = "hebergement";
/// Names the `mumble-server` executable to try before the usual install
/// locations. Read from the environment and never taken from the webview, so
/// a script in the page can never choose which program gets started.
const ENV_SERVER_PATH: &str = "FANCY_MUMBLE_SERVER";
/// Longest the exit handler waits for the port mapping to be removed and the
/// server to stop.
const EXIT_STOP_TIMEOUT: Duration = Duration::from_secs(8);

/// The hosting session, if this computer hosts.
#[derive(Debug, Default)]
pub(crate) struct HostingState {
    session: Mutex<Option<HostingSession>>,
}

impl HostingState {
    /// Application exit: remove the port mapping, then stop the server.
    ///
    /// Synchronous and safe on the main thread: the session stops on its own
    /// thread and runtime. If a start is still in progress the lock is busy;
    /// the leftover mapping is then removed at the next start (and expires
    /// within the hour anyway).
    pub(crate) fn shutdown_blocking(&self) {
        let session = match self.session.try_lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => {
                tracing::warn!("hosting is busy at exit: cannot stop it cleanly");
                return;
            }
        };
        if let Some(session) = session {
            match session.stop_blocking(EXIT_STOP_TIMEOUT) {
                Ok(()) => tracing::info!("hosting stopped at exit"),
                Err(e) => tracing::warn!("hosting stop at exit incomplete: {e}"),
            }
        }
    }

    /// Host the group in `groupe.json`, unless this computer already hosts:
    /// the mode either way. Shared by [`hosting_start`] and the election
    /// (`commands::group`), so both go through the same lock and a second
    /// server can never be started.
    pub(crate) async fn start_if_needed(
        &self,
        app: &tauri::AppHandle,
    ) -> Result<Mode, CommandError> {
        let dir = data_dir(app)?;
        let mut guard = self.session.lock().await;
        if let Some(session) = guard.as_ref() {
            return Ok(session.mode());
        }
        let config = load_group(&dir)?
            .ok_or_else(|| CommandError::new("group_missing", "no groupe.json"))?;
        let mut paths = HostingPaths::new(dir.join(HOSTING_DIR));
        paths.server_exe = configured_server();
        let session = HostingSession::start(&config, &paths, Arc::new(IgdMapper::new()))
            .await
            .inspect_err(|e| tracing::warn!("could not start hosting: {e}"))?;
        let mode = session.mode();
        *guard = Some(session);
        Ok(mode)
    }

    /// The mode while this computer hosts and its server is alive. A session
    /// whose server died is stopped here (port mapping removed), so the
    /// election can start over cleanly.
    pub(crate) async fn alive_mode(&self) -> Option<Mode> {
        let mut guard = self.session.lock().await;
        let session = guard.as_mut()?;
        if session.is_server_running() {
            return Some(session.mode());
        }
        tracing::warn!("the hosted server is no longer running: stopping the hosting session");
        if let Some(dead) = guard.take()
            && let Err(e) = dead.stop().await
        {
            tracing::warn!("cleanup of the dead hosting session incomplete: {e}");
        }
        None
    }

    /// Stop hosting, if this computer hosts.
    pub(crate) async fn stop_if_hosting(&self) -> Result<(), CommandError> {
        let mut guard = self.session.lock().await;
        if let Some(session) = guard.take() {
            session.stop().await?;
        }
        Ok(())
    }
}

/// An error the UI can translate: `code` is stable, `message` is English
/// detail for logs and bug reports. Never contains a secret.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommandError {
    code: &'static str,
    detail_code: Option<&'static str>,
    message: String,
}

impl CommandError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            detail_code: None,
            message: message.into(),
        }
    }

    /// The stable code, for the UI and for tests.
    pub(crate) fn code(&self) -> &'static str {
        self.code
    }
}

impl From<HostingError> for CommandError {
    fn from(e: HostingError) -> Self {
        Self {
            code: e.code(),
            detail_code: e.detail_code(),
            message: e.to_string(),
        }
    }
}

impl From<GroupError> for CommandError {
    fn from(e: GroupError) -> Self {
        Self {
            code: "group_invalid",
            detail_code: Some(e.code()),
            message: e.to_string(),
        }
    }
}

/// One member allowed to host, as the page sees and sends it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HostView {
    name: String,
    cert_sha256: String,
}

/// What the page may know about the group: no token, password or key.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GroupSummary {
    name: String,
    hostname: String,
    hosts: Vec<HostView>,
    channels: Vec<String>,
    /// Fingerprint the clients pin.
    server_cert_sha256: Option<String>,
    has_discord_webhook: bool,
}

impl From<&GroupConfig> for GroupSummary {
    fn from(config: &GroupConfig) -> Self {
        Self {
            name: config.name.clone(),
            hostname: config.hostname(),
            hosts: config
                .hosts
                .iter()
                .map(|h| HostView {
                    name: h.name.clone(),
                    cert_sha256: h.cert_sha256.clone(),
                })
                .collect(),
            channels: config.channels.clone(),
            server_cert_sha256: config.server_cert_sha256().ok(),
            has_discord_webhook: config.has_discord_webhook(),
        }
    }
}

/// Where hosting stands.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HostingStatus {
    /// The group, if `groupe.json` exists and is valid.
    group: Option<GroupSummary>,
    /// Why `groupe.json` could not be read, if it exists but is not valid.
    group_error: Option<CommandError>,
    /// Whether a `mumble-server` executable was found.
    server_found: bool,
    /// Whether this computer hosts right now.
    hosting: bool,
    mode: Option<Mode>,
    /// The address published on DuckDNS.
    published_ip: Option<String>,
    server_running: bool,
    port_mapped: bool,
}

/// Current state: group, server availability, hosting session.
#[tauri::command]
pub(crate) async fn hosting_status(
    app: tauri::AppHandle,
    state: tauri::State<'_, HostingState>,
) -> Result<HostingStatus, CommandError> {
    let dir = data_dir(&app)?;
    let mut guard = state.session.lock().await;
    Ok(status(&dir, guard.as_mut()))
}

/// Start hosting with the group in `groupe.json`. Already hosting: returns
/// the current status.
#[tauri::command]
pub(crate) async fn hosting_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, HostingState>,
) -> Result<HostingStatus, CommandError> {
    let dir = data_dir(&app)?;
    let _mode = state.start_if_needed(&app).await?;
    let mut guard = state.session.lock().await;
    Ok(status(&dir, guard.as_mut()))
}

/// Stop hosting: port mapping removed first, then the server stopped.
#[tauri::command]
pub(crate) async fn hosting_stop(
    app: tauri::AppHandle,
    state: tauri::State<'_, HostingState>,
) -> Result<HostingStatus, CommandError> {
    let dir = data_dir(&app)?;
    state.stop_if_hosting().await?;
    let mut guard = state.session.lock().await;
    Ok(status(&dir, guard.as_mut()))
}

/// Create a new group: random password, fresh server certificate. `hosts[0]`
/// is the primary host. An existing group is only replaced when `replace` is
/// set, and never while hosting.
#[tauri::command]
pub(crate) async fn group_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, HostingState>,
    name: String,
    duckdns_domain: String,
    duckdns_token: String,
    hosts: Vec<HostView>,
    replace: bool,
) -> Result<GroupSummary, CommandError> {
    let target = group_target(&app, &state, replace).await?;
    let hosts = hosts
        .into_iter()
        .map(|h| HostEntry {
            name: h.name,
            cert_sha256: h.cert_sha256,
        })
        .collect();
    let config = GroupConfig::create(&name, &duckdns_domain, &duckdns_token, hosts)?;
    config.save(&target)?;
    tracing::info!("group created");
    Ok(GroupSummary::from(&config))
}

/// Import a `groupe.json` received from the group: validated, then written
/// into the application data folder. Same replacement rules as
/// [`group_create`].
#[tauri::command]
pub(crate) async fn group_import(
    app: tauri::AppHandle,
    state: tauri::State<'_, HostingState>,
    path: String,
    replace: bool,
) -> Result<GroupSummary, CommandError> {
    let target = group_target(&app, &state, replace).await?;
    let config = GroupConfig::load(Path::new(&path))?;
    config.save(&target)?;
    tracing::info!("group imported");
    Ok(GroupSummary::from(&config))
}

/// Where a new group file goes, after checking it may be written there.
async fn group_target(
    app: &tauri::AppHandle,
    state: &HostingState,
    replace: bool,
) -> Result<PathBuf, CommandError> {
    if state.session.lock().await.is_some() {
        return Err(CommandError::new(
            "hosting_active",
            "stop hosting before changing the group",
        ));
    }
    let dir = data_dir(app)?;
    std::fs::create_dir_all(&dir).map_err(|e| CommandError::new("io_error", e.to_string()))?;
    let target = dir.join(GROUP_FILE_NAME);
    if target.exists() && !replace {
        return Err(CommandError::new("group_exists", "a group already exists"));
    }
    Ok(target)
}

pub(crate) fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, CommandError> {
    crate::e2e_data_dir(app).map_err(|e| CommandError::new("app_data_unavailable", e))
}

/// The group, `None` if there is no file.
pub(crate) fn load_group(dir: &Path) -> Result<Option<GroupConfig>, GroupError> {
    let path = dir.join(GROUP_FILE_NAME);
    if !path.exists() {
        return Ok(None);
    }
    GroupConfig::load(&path).map(Some)
}

fn configured_server() -> Option<PathBuf> {
    std::env::var_os(ENV_SERVER_PATH)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn status(dir: &Path, session: Option<&mut HostingSession>) -> HostingStatus {
    let (group, group_error) = match load_group(dir) {
        Ok(group) => (group.as_ref().map(GroupSummary::from), None),
        Err(e) => (None, Some(CommandError::from(e))),
    };
    let server_found =
        fancy_hosting::server::locate_server(configured_server().as_deref()).is_some();
    let mut status = HostingStatus {
        group,
        group_error,
        server_found,
        hosting: false,
        mode: None,
        published_ip: None,
        server_running: false,
        port_mapped: false,
    };
    if let Some(session) = session {
        status.hosting = true;
        status.mode = Some(session.mode());
        status.published_ip = session.published_ip().map(|ip| ip.to_string());
        status.server_running = session.is_server_running();
        status.port_mapped = session.has_port_mapping();
    }
    status
}
