//! The group's server, as a saved server the rest of the app knows.
//!
//! The page keeps saved servers in `servers.json` (a list of entries) and their
//! passwords in `passwords.json` (entry id to password), both through the store
//! plugin: see `ui/src/core/serverStorage.ts`, whose entry shape this module
//! writes. These functions work on the JSON values so they can be tested
//! without the plugin; `app_store` reads and writes them.
//!
//! The group's certificate is pinned for the group's address in the "trust on
//! first use" store, so connecting to it never asks the user about a new
//! certificate - and a server presenting any other certificate under that name
//! is refused.

use mumble_protocol::transport::server_trust::{KnownServers, normalize_fingerprint};
use serde_json::{Map, Value, json};

/// Where the app connects when this computer hosts.
pub(super) const LOCAL_HOST: &str = "127.0.0.1";

/// The group's server as a saved entry: what it is called, where it is and
/// its password. No `Debug`: it carries the password.
#[derive(Clone, Copy)]
pub(super) struct GroupServer<'a> {
    /// Name shown in the server list (the group's name).
    pub label: &'a str,
    /// `<sous-domaine>.duckdns.org`.
    pub host: &'a str,
    /// The Mumble port.
    pub port: u16,
    /// The group's server password. Secret.
    pub password: &'a str,
}

/// The login the app uses on the group's server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GroupLogin {
    /// User name sent to the server.
    pub username: String,
    /// The identity (client certificate) used, `None` for none.
    pub cert_label: Option<String>,
}

/// One saved server entry's address and login, read leniently: an entry
/// missing a field is not ours to judge.
fn entry_matches(entry: &Value, host: &str, port: u16) -> bool {
    let same_host = entry
        .get("host")
        .and_then(Value::as_str)
        .is_some_and(|h| h.trim().eq_ignore_ascii_case(host));
    let same_port = entry.get("port").and_then(Value::as_u64) == Some(u64::from(port));
    same_host && same_port
}

/// The login of the first saved entry for `host:port` (the list is newest
/// first), if there is one with a user name.
pub(super) fn find_login(servers: &[Value], host: &str, port: u16) -> Option<GroupLogin> {
    servers
        .iter()
        .filter(|entry| entry_matches(entry, host, port))
        .find_map(|entry| {
            let username = entry.get("username").and_then(Value::as_str)?.trim();
            if username.is_empty() {
                return None;
            }
            let cert_label = entry
                .get("cert_label")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Some(GroupLogin {
                username: username.to_owned(),
                cert_label,
            })
        })
}

/// Make sure the saved servers hold an entry for `login` on the group's
/// server, and that every entry for that address carries the group's password.
///
/// An entry with the same user name is updated in place (identity, and the
/// label if it had none); otherwise a new favourite entry is put first, with
/// the id `new_id` returns. Entries for other servers are left untouched.
/// Returns the id of the login's entry.
pub(super) fn upsert(
    servers: &mut Vec<Value>,
    passwords: &mut Map<String, Value>,
    server: &GroupServer<'_>,
    login: &GroupLogin,
    new_id: impl FnOnce() -> String,
) -> String {
    let GroupServer {
        label,
        host,
        port,
        password,
    } = *server;
    let mut found: Option<String> = None;
    for entry in servers.iter_mut() {
        if !entry_matches(entry, host, port) {
            continue;
        }
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        let Some(id) = object.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        // The group's password is the server's password, whoever logs in.
        let _previous = passwords.insert(id.clone(), Value::String(password.to_owned()));
        let same_user =
            object.get("username").and_then(Value::as_str) == Some(login.username.as_str());
        if same_user && found.is_none() {
            let cert = login.cert_label.clone().map_or(Value::Null, Value::String);
            let _previous = object.insert("cert_label".into(), cert);
            let unlabelled = object
                .get("label")
                .and_then(Value::as_str)
                .is_none_or(|l| l.trim().is_empty());
            if unlabelled {
                let _previous = object.insert("label".into(), Value::String(label.to_owned()));
            }
            found = Some(id);
        }
    }
    if let Some(id) = found {
        return id;
    }
    let id = new_id();
    servers.insert(
        0,
        json!({
            "id": id,
            "label": label,
            "host": host,
            "port": port,
            "username": login.username,
            "cert_label": login.cert_label,
            "favorite": true,
        }),
    );
    let _previous = passwords.insert(id.clone(), Value::String(password.to_owned()));
    id
}

/// `ab01...` (64 hex digits, the group file's form) as the store writes a
/// fingerprint: `AB:01:...`. `None` for anything that is not a SHA-256.
pub(super) fn colon_fingerprint(hex: &str) -> Option<String> {
    let hex = hex.trim();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let pairs: Vec<&str> = (0..32).filter_map(|i| hex.get(i * 2..i * 2 + 2)).collect();
    normalize_fingerprint(&pairs.join(":"))
}

/// Trust the group's certificate (`cert_sha256`, 64 hex digits) for
/// `host:port`, replacing whatever was trusted there before: the group file is
/// the authority on what its server presents.
pub(super) fn pin(
    store: &KnownServers,
    host: &str,
    port: u16,
    cert_sha256: &str,
) -> Result<(), String> {
    let fingerprint = colon_fingerprint(cert_sha256)
        .ok_or_else(|| "invalid certificate fingerprint".to_owned())?;
    store
        .trust(host, port, &fingerprint)
        .map_err(|e| format!("could not store the group's certificate: {e}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unwrap is acceptable in test code")]
mod tests {
    use super::*;

    const HOST: &str = "exemple.duckdns.org";
    const PORT: u16 = 64738;

    fn login(name: &str) -> GroupLogin {
        GroupLogin {
            username: name.into(),
            cert_label: Some("default".into()),
        }
    }

    fn server<'a>(host: &'a str, password: &'a str) -> GroupServer<'a> {
        GroupServer {
            label: "Les potes",
            host,
            port: PORT,
            password,
        }
    }

    fn run_upsert(
        servers: &mut Vec<Value>,
        passwords: &mut Map<String, Value>,
        name: &str,
    ) -> String {
        upsert(
            servers,
            passwords,
            &server(HOST, "MotDePasseExemple123"),
            &login(name),
            || "nouvel-id".into(),
        )
    }

    #[test]
    fn creates_a_favourite_entry_with_its_password() {
        let other = json!({"id": "x", "label": "Autre", "host": "autre.exemple", "port": 64738, "username": "Zoé", "cert_label": null});
        let mut servers = vec![other.clone()];
        let mut passwords = Map::new();
        let id = run_upsert(&mut servers, &mut passwords, "Zoé");
        assert_eq!(id, "nouvel-id");
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[1], other, "other servers are untouched");
        let entry = &servers[0];
        assert_eq!(entry["host"], HOST);
        assert_eq!(entry["port"], 64738);
        assert_eq!(entry["username"], "Zoé");
        assert_eq!(entry["cert_label"], "default");
        assert_eq!(entry["label"], "Les potes");
        assert_eq!(entry["favorite"], true);
        assert_eq!(passwords["nouvel-id"], "MotDePasseExemple123");
        assert!(!passwords.contains_key("x"));
        assert_eq!(find_login(&servers, HOST, PORT), Some(login("Zoé")));
    }

    #[test]
    fn running_twice_keeps_one_entry() {
        let mut servers = Vec::new();
        let mut passwords = Map::new();
        let first = run_upsert(&mut servers, &mut passwords, "Zoé");
        let again = upsert(
            &mut servers,
            &mut passwords,
            &server("EXEMPLE.duckdns.org", "NouveauMotDePasse456"),
            &login("Zoé"),
            || "autre-id".into(),
        );
        assert_eq!(first, again);
        assert_eq!(servers.len(), 1);
        assert_eq!(passwords.len(), 1);
        assert_eq!(passwords[&first], "NouveauMotDePasse456");
    }

    #[test]
    fn an_existing_entry_is_updated_and_its_label_kept() {
        let mut servers = vec![
            json!({"id": "a", "label": "Mon serveur", "host": HOST, "port": 64738, "username": "Zoé", "cert_label": null}),
            json!({"id": "b", "label": "", "host": HOST, "port": 64738, "username": "Autre", "cert_label": "x"}),
        ];
        let mut passwords = Map::new();
        let id = run_upsert(&mut servers, &mut passwords, "Zoé");
        assert_eq!(id, "a");
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0]["label"], "Mon serveur");
        assert_eq!(servers[0]["cert_label"], "default");
        // The other login on the same server gets the password too...
        assert_eq!(passwords["b"], "MotDePasseExemple123");
        // ...but keeps its own identity and label.
        assert_eq!(servers[1]["cert_label"], "x");
        assert_eq!(servers[1]["label"], "");
    }

    #[test]
    fn malformed_entries_are_left_alone() {
        let mut servers = vec![
            json!("pas un objet"),
            json!({"host": HOST, "port": 64738, "username": "Zoé"}),
        ];
        let mut passwords = Map::new();
        let id = run_upsert(&mut servers, &mut passwords, "Zoé");
        assert_eq!(id, "nouvel-id");
        assert_eq!(servers.len(), 3);
        assert_eq!(servers[1], json!("pas un objet"));
    }

    #[test]
    fn login_lookup() {
        let servers = vec![
            json!({"id": "a", "host": "autre.exemple", "port": 64738, "username": "X"}),
            json!({"id": "b", "host": HOST, "port": 1234, "username": "Y"}),
            json!({"id": "c", "host": HOST, "port": 64738, "username": "  "}),
            json!({"id": "d", "host": HOST, "port": 64738, "username": "Zoé", "cert_label": null}),
        ];
        assert_eq!(
            find_login(&servers, HOST, PORT),
            Some(GroupLogin {
                username: "Zoé".into(),
                cert_label: None
            })
        );
        assert_eq!(find_login(&servers[..3], HOST, PORT), None);
    }

    #[test]
    fn fingerprint_conversion() {
        let hex = "ab".repeat(32);
        let colon = colon_fingerprint(&hex).unwrap();
        assert_eq!(colon.len(), 32 * 3 - 1);
        assert!(colon.starts_with("AB:AB:"));
        assert_eq!(colon_fingerprint("abc"), None);
        assert_eq!(colon_fingerprint(&"zz".repeat(32)), None);
    }

    #[test]
    fn pinning_trusts_the_group_certificate_for_the_address() {
        let dir = tempfile::tempdir().unwrap();
        let store = KnownServers::at(dir.path().join("known_servers.json"));
        let hex = "0f".repeat(32);
        pin(&store, HOST, PORT, &hex).unwrap();
        pin(&store, LOCAL_HOST, PORT, &hex).unwrap();
        let expected = colon_fingerprint(&hex).unwrap();
        assert_eq!(store.get(HOST, PORT), Some(expected.clone()));
        assert_eq!(
            store.get("EXEMPLE.DUCKDNS.ORG", PORT),
            Some(expected.clone())
        );
        assert_eq!(store.get(LOCAL_HOST, PORT), Some(expected));
        // A new group certificate replaces the old pin.
        pin(&store, HOST, PORT, &"1e".repeat(32)).unwrap();
        assert_eq!(store.get(HOST, PORT), colon_fingerprint(&"1e".repeat(32)));
        assert!(pin(&store, HOST, PORT, "pas une empreinte").is_err());
    }
}
