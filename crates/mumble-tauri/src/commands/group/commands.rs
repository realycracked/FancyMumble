//! What the « Groupe » screen calls. Desktop only.
//!
//! None of these sends a secret to the page: the DuckDNS token, the server
//! password and the server key stay in `groupe.json` and, for the password,
//! in the saved-passwords store where every saved server's password lives.

use fancy_hosting::MUMBLE_PORT;
use fancy_hosting::group::GROUP_FILE_NAME;
use serde::Serialize;

use super::app_store;
use super::election::{self, ConnectRequest, ElectionState, ElectionStatus};
use super::identity::{self, DEFAULT_IDENTITY};
use super::saved_server::{self, GroupLogin, GroupServer};
use crate::commands::hosting::{self, CommandError, HostingState};

/// This app's place in the group, as the screen draws it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GroupOverview {
    /// The election's last status.
    status: ElectionStatus,
    /// Whether the app has a login for the group's server.
    joined: bool,
    /// The login's user name.
    username: Option<String>,
    /// The identity used for the group (`None`: connects without one).
    cert_label: Option<String>,
    /// That identity's certificate hash: what goes in a host list.
    cert_sha256: Option<String>,
    /// Rank in the group's host list (0 = primary host), `None` if not a
    /// host or no group.
    rank: Option<usize>,
}

fn overview(
    app: &tauri::AppHandle,
    election: &ElectionState,
) -> Result<GroupOverview, CommandError> {
    let dir = hosting::data_dir(app)?;
    let config = hosting::load_group(&dir).ok().flatten();
    let login = config
        .as_ref()
        .and_then(|config| app_store::group_login(app, &config.hostname(), MUMBLE_PORT));
    let cert_label = election::identity_label(login.as_ref()).map(str::to_owned);
    let cert_sha256 = match cert_label.as_deref() {
        // The default identity is the one a fresh profile gets anyway: made
        // now, so the create form has a hash to put in the host list.
        Some(DEFAULT_IDENTITY) => identity::ensure_identity_hash(&dir, DEFAULT_IDENTITY)
            .inspect_err(|e| tracing::warn!("no default identity: {e}"))
            .ok(),
        Some(label) => identity::identity_hash(&dir, label),
        None => None,
    };
    let rank = config
        .as_ref()
        .zip(cert_sha256.as_deref())
        .and_then(|(config, hash)| config.rank_of(hash));
    Ok(GroupOverview {
        status: election.status(),
        joined: login.is_some(),
        username: login.as_ref().map(|l| l.username.clone()),
        cert_label,
        cert_sha256,
        rank,
    })
}

/// This app's identity, rank and the election's status.
#[tauri::command]
pub(crate) async fn group_overview(
    app: tauri::AppHandle,
    election: tauri::State<'_, ElectionState>,
) -> Result<GroupOverview, CommandError> {
    overview(&app, &election)
}

/// Join the group in `groupe.json` (just created or imported): save its
/// server with its password under `username`, trust its certificate for its
/// address, and run the election.
#[tauri::command]
pub(crate) async fn group_join(
    app: tauri::AppHandle,
    election: tauri::State<'_, ElectionState>,
    username: String,
    cert_label: Option<String>,
) -> Result<GroupOverview, CommandError> {
    let username = identity::clean_username(&username)
        .ok_or_else(|| CommandError::new("username_invalid", "invalid user name"))?;
    let cert_label = cert_label.unwrap_or_else(|| DEFAULT_IDENTITY.to_owned());
    if !identity::valid_cert_label(&cert_label) {
        return Err(CommandError::new("identity_invalid", "invalid identity"));
    }
    let dir = hosting::data_dir(&app)?;
    let config = hosting::load_group(&dir)?
        .ok_or_else(|| CommandError::new("group_missing", "no groupe.json"))?;
    let _hash = identity::ensure_identity_hash(&dir, &cert_label)
        .map_err(|e| CommandError::new("identity_unavailable", e))?;
    let hostname = config.hostname();
    let server = GroupServer {
        label: &config.name,
        host: &hostname,
        port: MUMBLE_PORT,
        password: &config.server_password,
    };
    let login = GroupLogin {
        username,
        cert_label: Some(cert_label),
    };
    app_store::save_group_entry(&app, &server, &login)
        .map_err(|e| CommandError::new("saved_server_failed", e))?;
    let fingerprint = config.server_cert_sha256()?;
    let known =
        crate::known_servers(&app).map_err(|e| CommandError::new("trust_store_failed", e))?;
    saved_server::pin(&known, &hostname, MUMBLE_PORT, &fingerprint)
        .map_err(|e| CommandError::new("trust_store_failed", e))?;
    tracing::info!("joined the group: server saved and its certificate trusted");
    election.set_hosting_paused(false);
    election.restart(&app).await;
    overview(&app, &election)
}

/// « Héberger maintenant »: host right away, whatever the election was doing,
/// then connect to this computer's own server.
#[tauri::command]
pub(crate) async fn group_host_now(
    app: tauri::AppHandle,
    election: tauri::State<'_, ElectionState>,
) -> Result<GroupOverview, CommandError> {
    election.stop_run().await;
    let started = election::start_hosting(&app).await;
    // When it could not, the election does not try again by itself (the
    // user sees why and can ask again); either way it picks up from here,
    // connecting to this computer or to whoever hosts.
    election.set_hosting_paused(started.is_err());
    election.restart(&app).await;
    let _mode = started?;
    overview(&app, &election)
}

/// « Arrêter d'héberger »: stop, and do not host again by ourselves until
/// asked; the election then finds whoever else hosts.
#[tauri::command]
pub(crate) async fn group_stop_hosting(
    app: tauri::AppHandle,
    election: tauri::State<'_, ElectionState>,
    hosting: tauri::State<'_, HostingState>,
) -> Result<GroupOverview, CommandError> {
    election.set_hosting_paused(true);
    election.stop_run().await;
    let stopped = hosting.stop_if_hosting().await;
    election.restart(&app).await;
    stopped?;
    overview(&app, &election)
}

/// Run the election again, e.g. after the « Héberger automatiquement »
/// switch moved. Clears a stop made by hand.
#[tauri::command]
pub(crate) async fn group_election_restart(
    app: tauri::AppHandle,
    election: tauri::State<'_, ElectionState>,
) -> Result<GroupOverview, CommandError> {
    election.set_hosting_paused(false);
    election.restart(&app).await;
    overview(&app, &election)
}

/// The connection the election asked for, if one is waiting. Taken: each
/// request is acted on once.
#[tauri::command]
pub(crate) fn group_take_connect_request(
    election: tauri::State<'_, ElectionState>,
) -> Option<ConnectRequest> {
    election.take_request()
}

/// Longest label accepted from the page for the save dialog's file filter.
const MAX_FILTER_LABEL: usize = 64;

/// « Enregistrer groupe.json »: ask the user where, with the system's save
/// dialog, and write the group file there. `true` once written, `false` if
/// the user cancelled.
///
/// The dialog is opened from here rather than by the page, so the page never
/// chooses where the group's secrets are written: only the user does. That
/// keeps a script in the page from dropping the file somewhere it could read
/// it back.
#[tauri::command]
pub(crate) async fn group_export(
    app: tauri::AppHandle,
    filter_name: Option<String>,
) -> Result<bool, CommandError> {
    use tauri::Manager;
    use tauri_plugin_dialog::DialogExt;

    let dir = hosting::data_dir(&app)?;
    let config = hosting::load_group(&dir)?
        .ok_or_else(|| CommandError::new("group_missing", "no groupe.json"))?;
    let filter = filter_name
        .map(|name| {
            name.trim()
                .chars()
                .take(MAX_FILTER_LABEL)
                .collect::<String>()
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| GROUP_FILE_NAME.to_owned());
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app
        .dialog()
        .file()
        .set_file_name(GROUP_FILE_NAME)
        .add_filter(filter, &["json"]);
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    dialog.save_file(move |chosen| {
        let _sent = tx.send(chosen);
    });
    let Some(dest) = rx
        .await
        .ok()
        .flatten()
        .and_then(|chosen| chosen.into_path().ok())
    else {
        return Ok(false);
    };
    config.save(&dest)?;
    tracing::info!("group file exported");
    Ok(true)
}
