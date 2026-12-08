//! Trusting a server's TLS certificate ("trust on first use").
//!
//! A connection to a server whose certificate is unknown, or not the one the
//! user agreed to before, is refused by `mumble_protocol` with the presented
//! fingerprint (see `mumble_protocol::transport::server_trust`). The frontend
//! shows it; when the user says yes, it calls [`trust_server_certificate`] and
//! dials again.

use mumble_protocol::transport::server_trust::normalize_fingerprint;

/// Longest host name accepted, per RFC 1035.
const MAX_HOST_LEN: usize = 253;

/// Remember `fingerprint` as the certificate to expect from `host:port`.
///
/// Replaces whatever was stored for that server, which is how the user
/// accepts a certificate that changed. Refuses anything that is not a SHA-256
/// fingerprint (32 hexadecimal bytes separated by `:`) rather than storing
/// it, so a malformed value can never become a pin.
#[tauri::command]
pub(crate) fn trust_server_certificate(
    app: tauri::AppHandle,
    host: String,
    port: u16,
    fingerprint: String,
) -> Result<(), String> {
    let host = validate_host(&host)?;
    let fingerprint = normalize_fingerprint(&fingerprint)
        .ok_or_else(|| "not a SHA-256 certificate fingerprint".to_owned())?;
    crate::known_servers(&app)?
        .trust(host, port, &fingerprint)
        .map_err(|e| format!("could not store the server's fingerprint: {e}"))?;
    tracing::info!(host, port, %fingerprint, "server certificate trusted by the user");
    Ok(())
}

/// The host, trimmed, if it could be one a connection was made to.
fn validate_host(host: &str) -> Result<&str, String> {
    let host = host.trim();
    if host.is_empty() || host.len() > MAX_HOST_LEN || host.chars().any(char::is_whitespace) {
        return Err("invalid server address".into());
    }
    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_trimmed() {
        assert_eq!(validate_host("  example.org "), Ok("example.org"));
    }

    #[test]
    fn an_empty_or_spaced_host_is_refused() {
        assert!(validate_host("").is_err());
        assert!(validate_host("   ").is_err());
        assert!(validate_host("exa mple.org").is_err());
        assert!(validate_host(&"a".repeat(MAX_HOST_LEN + 1)).is_err());
    }
}
