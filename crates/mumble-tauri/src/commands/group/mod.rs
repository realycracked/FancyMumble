//! The « Groupe » screen's backend and the election at launch
//! (`docs/HEBERGEMENT-AUTOMATIQUE.md`, steps 2 and 3). Desktop only, like
//! [`crate::commands::hosting`], which it builds on.
//!
//! - `saved_server` / `app_store`: once a group is created or imported, the
//!   app has a saved server for `<sous-domaine>.duckdns.org:64738` with the
//!   group's password, and the group's certificate is trusted for that
//!   address, so nobody is ever asked about a "new server" for it.
//! - `identity`: which identity is "me" in the host list.
//! - `election`: who hosts, in the background at launch and again when the
//!   connection to the group's host is lost.
//! - `commands`: what the screen calls.

mod app_store;
pub(crate) mod commands;
mod election;
mod identity;
mod saved_server;

pub(crate) use election::ElectionState;

/// Wire the group to the running app: its state, the lost-connection
/// listener, and the election at launch. Called once, from `setup`.
pub(crate) fn init(app: &tauri::AppHandle) {
    use tauri::Manager;
    let _managed = app.manage(ElectionState::default());
    election::listen_for_lost_connections(app);
    election::start_at_launch(app);
}
