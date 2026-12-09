//! The page's own stores, read and written from here.
//!
//! Saved servers (`servers.json`), their passwords (`passwords.json`) and the
//! preferences (`preferences.json`) belong to the page (`serverStorage.ts`,
//! `preferencesStorage.ts`). They go through the store plugin rather than the
//! files on disk: the plugin keeps one instance per file, shared with the page,
//! so a change made here is what the page reads next, with no stale copy on
//! either side.

use std::sync::Arc;

use serde_json::{Map, Value};
use tauri_plugin_store::{Store, StoreExt};

use super::saved_server::{self, GroupLogin, GroupServer};

const SERVERS_FILE: &str = "servers.json";
const SERVERS_KEY: &str = "servers";
const PASSWORDS_FILE: &str = "passwords.json";
const PASSWORDS_KEY: &str = "passwords";
const PREFERENCES_FILE: &str = "preferences.json";
const PREFERENCES_KEY: &str = "preferences";
/// The preference behind the « Héberger automatiquement » switch. Absent
/// means on: the switch defaults to on for the hosts of the list.
const AUTO_HOST_PREF: &str = "groupAutoHost";

/// The store for `file`, at the path the page uses for it (the data folder,
/// or the e2e harness's folder).
fn open(app: &tauri::AppHandle, file: &str) -> Result<Arc<Store<tauri::Wry>>, String> {
    let path = crate::e2e_data_dir(app)?.join(file);
    app.store(path).map_err(|e| e.to_string())
}

/// The saved servers, newest first.
pub(super) fn saved_servers(app: &tauri::AppHandle) -> Result<Vec<Value>, String> {
    let store = open(app, SERVERS_FILE)?;
    Ok(store
        .get(SERVERS_KEY)
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default())
}

/// The group's login among the saved servers, if there is one.
pub(super) fn group_login(app: &tauri::AppHandle, host: &str, port: u16) -> Option<GroupLogin> {
    saved_servers(app)
        .inspect_err(|e| tracing::warn!("could not read the saved servers: {e}"))
        .ok()
        .and_then(|servers| saved_server::find_login(&servers, host, port))
}

/// Save (or update) the group's server entry and its password, then write
/// both files at once rather than on the plugin's debounce.
pub(super) fn save_group_entry(
    app: &tauri::AppHandle,
    server: &GroupServer<'_>,
    login: &GroupLogin,
) -> Result<(), String> {
    let servers_store = open(app, SERVERS_FILE)?;
    let passwords_store = open(app, PASSWORDS_FILE)?;
    let mut servers = servers_store
        .get(SERVERS_KEY)
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    let mut passwords: Map<String, Value> = passwords_store
        .get(PASSWORDS_KEY)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let _id = saved_server::upsert(&mut servers, &mut passwords, server, login, || {
        uuid::Uuid::new_v4().to_string()
    });
    servers_store.set(SERVERS_KEY, Value::Array(servers));
    passwords_store.set(PASSWORDS_KEY, Value::Object(passwords));
    servers_store.save().map_err(|e| e.to_string())?;
    passwords_store.save().map_err(|e| e.to_string())
}

/// The « Héberger automatiquement » switch, on unless turned off.
pub(super) fn auto_host_preference(app: &tauri::AppHandle) -> bool {
    open(app, PREFERENCES_FILE)
        .ok()
        .and_then(|store| store.get(PREFERENCES_KEY))
        .and_then(|prefs| prefs.get(AUTO_HOST_PREF).and_then(Value::as_bool))
        .unwrap_or(true)
}
