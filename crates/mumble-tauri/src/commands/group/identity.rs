//! Which identity is "me" in the group, and its certificate hash.
//!
//! A group's host list names its members by the SHA-256 of their client
//! certificate (DER, lowercase hex). The identity used is the one the group's
//! saved server entry connects with; before there is one, the identity every
//! fresh profile gets, `default`.

use std::path::Path;

use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;

use crate::state::pchat::IdentityStore;

/// The identity a fresh profile connects with (see `AddServerDialog`).
pub(super) const DEFAULT_IDENTITY: &str = "default";

/// Longest name accepted for the group's saved login, like Mumble's own limit
/// on user names.
const MAX_USERNAME_CHARS: usize = 64;

/// SHA-256 of the first certificate in `pem`, as the host list writes it.
pub(super) fn cert_sha256_from_pem(pem: &[u8]) -> Option<String> {
    let der = CertificateDer::pem_slice_iter(pem).next()?.ok()?;
    Some(fancy_hosting::group::sha256_hex(der.as_ref()))
}

/// The certificate hash of identity `label`, `None` if it has no certificate.
pub(super) fn identity_hash(data_dir: &Path, label: &str) -> Option<String> {
    let (cert, _key) = IdentityStore::new(data_dir.to_path_buf()).load_cert(label);
    cert.as_deref().and_then(cert_sha256_from_pem)
}

/// The certificate hash of identity `label`, creating its certificate first if
/// it has none yet.
pub(super) fn ensure_identity_hash(data_dir: &Path, label: &str) -> Result<String, String> {
    IdentityStore::new(data_dir.to_path_buf()).generate_cert(label)?;
    identity_hash(data_dir, label).ok_or_else(|| "the identity has no readable certificate".into())
}

/// Same rules as the connect command's (`commands::connection`): the label is
/// a folder name, so one path component of a conservative alphabet.
pub(super) fn valid_cert_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 64
        && label != "."
        && label != ".."
        && label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The user name, trimmed, if it can be sent as a Mumble login.
pub(super) fn clean_username(name: &str) -> Option<String> {
    let name = name.trim();
    let chars = name.chars().count();
    ((1..=MAX_USERNAME_CHARS).contains(&chars) && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unwrap is acceptable in test code")]
mod tests {
    use super::*;

    #[test]
    fn hash_is_the_sha256_of_the_der() {
        let certified = rcgen::generate_simple_self_signed(vec!["exemple".to_owned()]).unwrap();
        let expected = fancy_hosting::group::sha256_hex(certified.cert.der().as_ref());
        let hash = cert_sha256_from_pem(certified.cert.pem().as_bytes()).unwrap();
        assert_eq!(hash, expected);
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }

    #[test]
    fn no_certificate_no_hash() {
        assert_eq!(cert_sha256_from_pem(b""), None);
        assert_eq!(cert_sha256_from_pem(b"not a pem"), None);
    }

    #[test]
    fn identity_is_created_on_demand_and_stable() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(identity_hash(dir.path(), DEFAULT_IDENTITY), None);
        let first = ensure_identity_hash(dir.path(), DEFAULT_IDENTITY).unwrap();
        let again = ensure_identity_hash(dir.path(), DEFAULT_IDENTITY).unwrap();
        assert_eq!(first, again);
        assert_eq!(identity_hash(dir.path(), DEFAULT_IDENTITY), Some(first));
    }

    #[test]
    fn labels_and_names() {
        assert!(valid_cert_label("default"));
        assert!(valid_cert_label("Mon-id_2.0"));
        for bad in ["", ".", "..", "a/b", "a\\b", "é", "a b"] {
            assert!(!valid_cert_label(bad), "{bad}");
        }
        assert_eq!(clean_username("  Zoé "), Some("Zoé".to_owned()));
        assert_eq!(clean_username("   "), None);
        assert_eq!(clean_username("a\nb"), None);
        let long: String = std::iter::repeat_n('x', MAX_USERNAME_CHARS + 1).collect();
        assert_eq!(clean_username(&long), None);
    }
}
