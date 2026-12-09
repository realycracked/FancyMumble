//! The group file, `groupe.json`: created once, then handed to every member.
//!
//! It carries secrets (the DuckDNS token, the server password and the server's
//! private key), so it is never logged: [`GroupConfig`]'s `Debug` redacts them
//! and parse errors never quote the file.

use std::collections::HashSet;
use std::fmt;
use std::io::Read;
use std::path::Path;

use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Name of the group file, in the application data folder.
pub const GROUP_FILE_NAME: &str = "groupe.json";
/// The file format version this crate writes and reads.
pub const FORMAT_VERSION: u32 = 1;
/// Length of a generated server password.
pub const PASSWORD_LEN: usize = 20;
/// Shortest server password accepted from an imported file.
pub const MIN_PASSWORD_LEN: usize = 8;
/// Longest server password accepted.
pub const MAX_PASSWORD_LEN: usize = 128;
/// The DuckDNS zone every group name lives in.
pub const DUCKDNS_ZONE: &str = "duckdns.org";

/// A `groupe.json` is a few kilobytes; anything far bigger is not one.
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_HOSTS: usize = 16;
const MAX_CHANNELS: usize = 64;
const MAX_LABEL_CHARS: usize = 64;
const MAX_WEBHOOK_CHARS: usize = 512;

/// Password alphabet: letters and digits only, so the password survives being
/// read out over voice or typed on a phone.
const PASSWORD_ALPHABET: &[u8; 62] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// One member allowed to host, identified by their client certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostEntry {
    /// Name shown in the UI.
    pub name: String,
    /// SHA-256 of the member's client certificate (DER), 64 lowercase hex
    /// digits: the same hash Mumble shows for a registered user.
    pub cert_sha256: String,
}

/// The whole group: how to find the host, how to get in, who may host.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupConfig {
    /// File format version ([`FORMAT_VERSION`]).
    pub version: u32,
    /// Display name of the group.
    pub name: String,
    /// DuckDNS subdomain, without `.duckdns.org`.
    pub duckdns_domain: String,
    /// DuckDNS account token: whoever has it can move the name. Secret.
    pub duckdns_token: String,
    /// Server password. Mandatory. Secret.
    pub server_password: String,
    /// The group's server certificate, PEM. Every host serves the same one, so
    /// a change of host does not look like an impostor to the clients.
    pub server_cert_pem: String,
    /// The certificate's private key, PEM. Secret.
    pub server_key_pem: String,
    /// Members allowed to host, in order: index 0 is the primary host, the
    /// others are backups by rank.
    pub hosts: Vec<HostEntry>,
    /// Channel names to create on a fresh server (spec: « salons »).
    #[serde(default)]
    pub channels: Vec<String>,
    /// Optional Discord webhook to announce who hosts. Secret (anyone holding
    /// it can post). Empty or absent means none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discord_webhook: Option<String>,
}

/// What is wrong with a group file. [`GroupError::code`] is stable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GroupError {
    /// Written by a newer version of the app.
    #[error("unsupported groupe.json version {0}")]
    UnsupportedVersion(u32),
    /// Group name empty, too long or with control characters.
    #[error("invalid group name")]
    NameInvalid,
    /// Not a valid DuckDNS subdomain.
    #[error("invalid DuckDNS subdomain")]
    DuckDnsDomainInvalid,
    /// Not a plausible DuckDNS token.
    #[error("invalid DuckDNS token")]
    DuckDnsTokenInvalid,
    /// No server password: hosting is refused without one.
    #[error("server password missing")]
    PasswordMissing,
    /// Server password shorter than [`MIN_PASSWORD_LEN`].
    #[error("server password too short")]
    PasswordTooShort,
    /// Server password too long or with control characters.
    #[error("server password contains forbidden characters or is too long")]
    PasswordInvalid,
    /// The certificate PEM does not hold a certificate.
    #[error("invalid server certificate")]
    CertificateInvalid,
    /// The key PEM does not hold a private key.
    #[error("invalid server private key")]
    KeyInvalid,
    /// Nobody may host.
    #[error("the group has no host")]
    HostsEmpty,
    /// More than the supported number of hosts.
    #[error("too many hosts")]
    TooManyHosts,
    /// A host entry has a bad name or hash.
    #[error("host #{index} is invalid")]
    HostInvalid {
        /// Position in the host list.
        index: usize,
    },
    /// The same certificate appears twice in the host list.
    #[error("host #{index} is listed twice")]
    HostDuplicate {
        /// Position of the second occurrence.
        index: usize,
    },
    /// A channel name is empty, too long or has control characters.
    #[error("invalid channel name")]
    ChannelInvalid,
    /// The Discord webhook is not an https URL.
    #[error("invalid Discord webhook")]
    WebhookInvalid,
    /// The file is far too large to be a group file.
    #[error("groupe.json is too large")]
    TooLarge,
    /// Not JSON, or not the expected shape. Never quotes the content.
    #[error("groupe.json is malformed: {0}")]
    Malformed(String),
    /// Reading or writing the file failed.
    #[error("file error: {0}")]
    Io(String),
    /// The server certificate could not be generated.
    #[error("certificate generation failed: {0}")]
    CertGeneration(String),
}

impl GroupError {
    /// Stable identifier for the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedVersion(_) => "version_unsupported",
            Self::NameInvalid => "name_invalid",
            Self::DuckDnsDomainInvalid => "duckdns_domain_invalid",
            Self::DuckDnsTokenInvalid => "duckdns_token_invalid",
            Self::PasswordMissing => "password_missing",
            Self::PasswordTooShort => "password_too_short",
            Self::PasswordInvalid => "password_invalid",
            Self::CertificateInvalid => "certificate_invalid",
            Self::KeyInvalid => "key_invalid",
            Self::HostsEmpty => "hosts_empty",
            Self::TooManyHosts => "hosts_too_many",
            Self::HostInvalid { .. } => "host_invalid",
            Self::HostDuplicate { .. } => "host_duplicate",
            Self::ChannelInvalid => "channel_invalid",
            Self::WebhookInvalid => "webhook_invalid",
            Self::TooLarge => "file_too_large",
            Self::Malformed(_) => "file_malformed",
            Self::Io(_) => "io_error",
            Self::CertGeneration(_) => "cert_generation_failed",
        }
    }
}

impl GroupConfig {
    /// A new group: random 20-character password and a fresh self-signed
    /// server certificate for `<duckdns_domain>.duckdns.org`.
    ///
    /// `duckdns_domain` may be given as `name`, `name.duckdns.org` or a URL;
    /// it is normalised to the bare subdomain. `hosts[0]` is the primary host.
    pub fn create(
        name: &str,
        duckdns_domain: &str,
        duckdns_token: &str,
        hosts: Vec<HostEntry>,
    ) -> Result<Self, GroupError> {
        let duckdns_domain = normalize_duckdns_domain(duckdns_domain);
        validate_duckdns_domain(&duckdns_domain)?;
        let hostname = format!("{duckdns_domain}.{DUCKDNS_ZONE}");
        let (server_cert_pem, server_key_pem) = generate_certificate(&hostname)?;
        let hosts = hosts
            .into_iter()
            .map(|h| HostEntry {
                name: h.name.trim().to_owned(),
                cert_sha256: h.cert_sha256.trim().to_ascii_lowercase(),
            })
            .collect();
        let config = Self {
            version: FORMAT_VERSION,
            name: name.trim().to_owned(),
            duckdns_domain,
            duckdns_token: duckdns_token.trim().to_owned(),
            server_password: generate_password(),
            server_cert_pem,
            server_key_pem,
            hosts,
            channels: Vec::new(),
            discord_webhook: None,
        };
        config.validate()?;
        Ok(config)
    }

    /// Check every field. The first problem found is returned.
    pub fn validate(&self) -> Result<(), GroupError> {
        if self.version != FORMAT_VERSION {
            return Err(GroupError::UnsupportedVersion(self.version));
        }
        if !is_valid_label(&self.name) {
            return Err(GroupError::NameInvalid);
        }
        validate_duckdns_domain(&self.duckdns_domain)?;
        validate_duckdns_token(&self.duckdns_token)?;
        validate_password(&self.server_password)?;
        validate_certificate(&self.server_cert_pem)?;
        validate_key(&self.server_key_pem)?;
        validate_hosts(&self.hosts)?;
        validate_channels(&self.channels)?;
        validate_webhook(self.discord_webhook.as_deref())
    }

    /// `<duckdns_domain>.duckdns.org`.
    pub fn hostname(&self) -> String {
        format!("{}.{DUCKDNS_ZONE}", self.duckdns_domain)
    }

    /// Rank of the member with this client certificate hash in the host list
    /// (0 = primary host), or `None` if they may not host.
    pub fn rank_of(&self, cert_sha256: &str) -> Option<usize> {
        self.hosts
            .iter()
            .position(|h| h.cert_sha256.eq_ignore_ascii_case(cert_sha256.trim()))
    }

    /// SHA-256 of the server certificate (DER), lowercase hex: what clients
    /// pin instead of trusting a certificate authority.
    pub fn server_cert_sha256(&self) -> Result<String, GroupError> {
        let der = first_certificate(&self.server_cert_pem)?;
        Ok(sha256_hex(der.as_ref()))
    }

    /// Whether a non-empty Discord webhook is set.
    pub fn has_discord_webhook(&self) -> bool {
        self.discord_webhook
            .as_deref()
            .is_some_and(|w| !w.trim().is_empty())
    }

    /// Parse and validate a group file's bytes.
    pub fn from_json(bytes: &[u8]) -> Result<Self, GroupError> {
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_FILE_BYTES {
            return Err(GroupError::TooLarge);
        }
        let config: Self = serde_json::from_slice(bytes).map_err(|e| malformed(&e))?;
        config.validate()?;
        Ok(config)
    }

    /// Serialise (pretty-printed) after validating.
    pub fn to_json(&self) -> Result<Vec<u8>, GroupError> {
        self.validate()?;
        serde_json::to_vec_pretty(self).map_err(|e| malformed(&e))
    }

    /// Read and validate a group file. Files larger than a group file can
    /// possibly be are refused before being read in full.
    pub fn load(path: &Path) -> Result<Self, GroupError> {
        let file = std::fs::File::open(path).map_err(|e| GroupError::Io(e.to_string()))?;
        let mut bytes = Vec::new();
        let _read = file
            .take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| GroupError::Io(e.to_string()))?;
        Self::from_json(&bytes)
    }

    /// Validate, then write atomically (temporary file + rename), private to
    /// the user on unix.
    pub fn save(&self, path: &Path) -> Result<(), GroupError> {
        let bytes = self.to_json()?;
        crate::fsutil::write_private_atomic(path, &bytes).map_err(|e| GroupError::Io(e.to_string()))
    }
}

/// Secrets are replaced by `<redacted>` so a `{:?}` in a log line is safe.
impl fmt::Debug for GroupConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const REDACTED: &str = "<redacted>";
        f.debug_struct("GroupConfig")
            .field("version", &self.version)
            .field("name", &self.name)
            .field("duckdns_domain", &self.duckdns_domain)
            .field("duckdns_token", &REDACTED)
            .field("server_password", &REDACTED)
            .field(
                "server_cert_pem",
                &format_args!("<{} bytes>", self.server_cert_pem.len()),
            )
            .field("server_key_pem", &REDACTED)
            .field("hosts", &self.hosts)
            .field("channels", &self.channels)
            .field(
                "discord_webhook",
                &self.discord_webhook.as_ref().map(|_| REDACTED),
            )
            .finish()
    }
}

/// `serde_json`'s messages can quote the offending value (a token, a key), so
/// only the category and position are kept.
fn malformed(e: &serde_json::Error) -> GroupError {
    GroupError::Malformed(format!(
        "{:?} error at line {} column {}",
        e.classify(),
        e.line(),
        e.column()
    ))
}

/// `Name.DuckDNS.org`, `https://name.duckdns.org/` and `name` all become `name`.
pub fn normalize_duckdns_domain(input: &str) -> String {
    let lower = input.trim().to_ascii_lowercase();
    let no_scheme = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let no_slash = no_scheme.trim_end_matches('/');
    no_slash
        .strip_suffix(DUCKDNS_ZONE)
        .and_then(|s| s.strip_suffix('.'))
        .unwrap_or(no_slash)
        .to_owned()
}

/// A DNS label: 1 to 63 of `a-z`, `0-9`, `-`, not starting or ending with `-`.
pub fn validate_duckdns_domain(domain: &str) -> Result<(), GroupError> {
    let ok = !domain.is_empty()
        && domain.len() <= 63
        && !domain.starts_with('-')
        && !domain.ends_with('-')
        && domain
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(GroupError::DuckDnsDomainInvalid)
    }
}

/// DuckDNS tokens are UUIDs; accept any 8 to 64 letters, digits and dashes,
/// which also keeps the value safe to put in a query string.
pub fn validate_duckdns_token(token: &str) -> Result<(), GroupError> {
    let ok = (8..=64).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(GroupError::DuckDnsTokenInvalid)
    }
}

/// Mandatory, at least [`MIN_PASSWORD_LEN`] characters, no control
/// characters (a newline could otherwise inject lines into the server's ini).
pub fn validate_password(password: &str) -> Result<(), GroupError> {
    if password.is_empty() {
        return Err(GroupError::PasswordMissing);
    }
    let chars = password.chars().count();
    if chars > MAX_PASSWORD_LEN || password.chars().any(char::is_control) {
        return Err(GroupError::PasswordInvalid);
    }
    if chars < MIN_PASSWORD_LEN {
        return Err(GroupError::PasswordTooShort);
    }
    Ok(())
}

fn validate_certificate(pem: &str) -> Result<(), GroupError> {
    first_certificate(pem).map(|_| ())
}

fn first_certificate(pem: &str) -> Result<CertificateDer<'static>, GroupError> {
    CertificateDer::pem_slice_iter(pem.as_bytes())
        .next()
        .and_then(Result::ok)
        .ok_or(GroupError::CertificateInvalid)
}

fn validate_key(pem: &str) -> Result<(), GroupError> {
    PrivateKeyDer::from_pem_slice(pem.as_bytes())
        .map(|_| ())
        .map_err(|_| GroupError::KeyInvalid)
}

fn validate_hosts(hosts: &[HostEntry]) -> Result<(), GroupError> {
    if hosts.is_empty() {
        return Err(GroupError::HostsEmpty);
    }
    if hosts.len() > MAX_HOSTS {
        return Err(GroupError::TooManyHosts);
    }
    let mut seen = HashSet::new();
    for (index, host) in hosts.iter().enumerate() {
        if !is_valid_label(&host.name) || !is_sha256_hex(&host.cert_sha256) {
            return Err(GroupError::HostInvalid { index });
        }
        if !seen.insert(host.cert_sha256.as_str()) {
            return Err(GroupError::HostDuplicate { index });
        }
    }
    Ok(())
}

fn validate_channels(channels: &[String]) -> Result<(), GroupError> {
    if channels.len() > MAX_CHANNELS || !channels.iter().all(|c| is_valid_label(c)) {
        return Err(GroupError::ChannelInvalid);
    }
    Ok(())
}

fn validate_webhook(webhook: Option<&str>) -> Result<(), GroupError> {
    let Some(url) = webhook.map(str::trim).filter(|w| !w.is_empty()) else {
        return Ok(());
    };
    let ok = url.starts_with("https://")
        && url.len() <= MAX_WEBHOOK_CHARS
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok {
        Ok(())
    } else {
        Err(GroupError::WebhookInvalid)
    }
}

/// A display name: trimmed, 1 to 64 characters, no control characters.
fn is_valid_label(label: &str) -> bool {
    let chars = label.chars().count();
    label.trim() == label
        && (1..=MAX_LABEL_CHARS).contains(&chars)
        && !label.chars().any(char::is_control)
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Lowercase hex SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// [`PASSWORD_LEN`] letters and digits from the thread-local CSPRNG.
///
/// Bytes of 248 and above are rejected: 248 is 4 × 62, so what remains maps
/// onto the alphabet uniformly.
pub fn generate_password() -> String {
    let mut out = String::with_capacity(PASSWORD_LEN);
    while out.len() < PASSWORD_LEN {
        let bytes: [u8; 32] = rand::random();
        let accepted = bytes.into_iter().filter(|b| *b < 248);
        for b in accepted.take(PASSWORD_LEN - out.len()) {
            let c = PASSWORD_ALPHABET
                .get(usize::from(b % 62))
                .copied()
                .unwrap_or(b'x');
            out.push(char::from(c));
        }
    }
    out
}

/// A self-signed certificate for `hostname` (ECDSA P-256, the rcgen default
/// with the ring backend): `(certificate PEM, PKCS#8 key PEM)`.
fn generate_certificate(hostname: &str) -> Result<(String, String), GroupError> {
    let err = |e: rcgen::Error| GroupError::CertGeneration(e.to_string());
    let mut params = rcgen::CertificateParams::new(vec![hostname.to_owned()]).map_err(err)?;
    let mut dn = rcgen::DistinguishedName::new();
    dn.push(rcgen::DnType::CommonName, hostname);
    dn.push(rcgen::DnType::OrganizationName, "Fancy Mumble");
    params.distinguished_name = dn;
    let key = rcgen::KeyPair::generate().map_err(err)?;
    let cert = params.self_signed(&key).map_err(err)?;
    Ok((cert.pem(), key.serialize_pem()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(c: char) -> String {
        std::iter::repeat_n(c, 64).collect()
    }

    fn hosts() -> Vec<HostEntry> {
        vec![
            HostEntry {
                name: "Alice".into(),
                cert_sha256: hash('a'),
            },
            HostEntry {
                name: "Bob".into(),
                cert_sha256: hash('b'),
            },
        ]
    }

    fn sample() -> GroupConfig {
        GroupConfig::create(
            "Les potes",
            "exemple",
            "00000000-0000-0000-0000-000000000000",
            hosts(),
        )
        .unwrap()
    }

    #[test]
    fn create_generates_password_and_certificate() {
        let config = sample();
        assert_eq!(config.version, FORMAT_VERSION);
        assert_eq!(config.server_password.len(), PASSWORD_LEN);
        assert!(
            config
                .server_password
                .bytes()
                .all(|b| b.is_ascii_alphanumeric())
        );
        assert!(config.server_cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(config.server_key_pem.contains("PRIVATE KEY"));
        assert_eq!(config.hostname(), "exemple.duckdns.org");
        assert_eq!(config.server_cert_sha256().unwrap().len(), 64);
        config.validate().unwrap();
    }

    #[test]
    fn two_groups_never_share_secrets() {
        let (a, b) = (sample(), sample());
        assert_ne!(a.server_password, b.server_password);
        assert_ne!(a.server_key_pem, b.server_key_pem);
        assert_ne!(
            a.server_cert_sha256().unwrap(),
            b.server_cert_sha256().unwrap()
        );
    }

    #[test]
    fn generated_password_is_alphanumeric_and_varied() {
        let passwords: HashSet<String> = (0..50).map(|_| generate_password()).collect();
        assert_eq!(passwords.len(), 50);
        for p in &passwords {
            assert_eq!(p.len(), PASSWORD_LEN);
            assert!(p.bytes().all(|b| b.is_ascii_alphanumeric()));
        }
    }

    #[test]
    fn debug_redacts_every_secret() {
        let mut config = sample();
        config.discord_webhook = Some("https://discord.com/api/webhooks/1/secret-part".into());
        let shown = format!("{config:?}");
        assert!(!shown.contains(&config.duckdns_token));
        assert!(!shown.contains(&config.server_password));
        assert!(!shown.contains("PRIVATE KEY"));
        assert!(!shown.contains("secret-part"));
        assert!(shown.contains("exemple"));
        assert!(shown.contains("<redacted>"));
    }

    #[test]
    fn domain_normalisation() {
        for input in [
            "exemple",
            " Exemple ",
            "exemple.duckdns.org",
            "https://exemple.duckdns.org/",
            "http://EXEMPLE.DuckDNS.org",
        ] {
            assert_eq!(normalize_duckdns_domain(input), "exemple", "{input}");
        }
        assert_eq!(normalize_duckdns_domain("a.b"), "a.b");
    }

    #[test]
    fn domain_validation() {
        for ok in ["exemple", "les-potes-2", "a"] {
            assert!(validate_duckdns_domain(ok).is_ok(), "{ok}");
        }
        let too_long: String = std::iter::repeat_n('a', 64).collect();
        for bad in [
            "",
            "-a",
            "a-",
            "a.b",
            "a b",
            "A",
            "exemple&token=x",
            &too_long,
        ] {
            assert_eq!(
                validate_duckdns_domain(bad),
                Err(GroupError::DuckDnsDomainInvalid),
                "{bad}"
            );
        }
    }

    #[test]
    fn token_validation() {
        assert!(validate_duckdns_token("00000000-0000-0000-0000-000000000000").is_ok());
        for bad in ["", "short", "has space in it", "a&b=c-12345", "é1234567"] {
            assert_eq!(
                validate_duckdns_token(bad),
                Err(GroupError::DuckDnsTokenInvalid),
                "{bad}"
            );
        }
    }

    #[test]
    fn password_validation() {
        assert_eq!(validate_password(""), Err(GroupError::PasswordMissing));
        assert_eq!(
            validate_password("short"),
            Err(GroupError::PasswordTooShort)
        );
        assert_eq!(
            validate_password("line\nbreak-injection"),
            Err(GroupError::PasswordInvalid)
        );
        let long: String = std::iter::repeat_n('x', MAX_PASSWORD_LEN + 1).collect();
        assert_eq!(validate_password(&long), Err(GroupError::PasswordInvalid));
        assert!(validate_password("Spécial \"quote\", ; = \\ ok").is_ok());
    }

    #[test]
    fn host_list_validation() {
        let mut config = sample();
        config.hosts.clear();
        assert_eq!(config.validate(), Err(GroupError::HostsEmpty));

        let mut config = sample();
        config.hosts[1].cert_sha256 = hash('a');
        assert_eq!(
            config.validate(),
            Err(GroupError::HostDuplicate { index: 1 })
        );

        let mut config = sample();
        config.hosts[0].cert_sha256 = "abc".into();
        assert_eq!(config.validate(), Err(GroupError::HostInvalid { index: 0 }));

        let mut config = sample();
        config.hosts[1].name = String::new();
        assert_eq!(config.validate(), Err(GroupError::HostInvalid { index: 1 }));

        let mut config = sample();
        config.hosts = (0..=MAX_HOSTS)
            .map(|i| HostEntry {
                name: format!("h{i}"),
                cert_sha256: format!("{i:064x}"),
            })
            .collect();
        assert_eq!(config.validate(), Err(GroupError::TooManyHosts));
    }

    #[test]
    fn create_normalises_hosts() {
        let config = GroupConfig::create(
            "g",
            "exemple",
            "00000000-0000-0000-0000-000000000000",
            vec![HostEntry {
                name: "  Alice ".into(),
                cert_sha256: hash('A'),
            }],
        )
        .unwrap();
        assert_eq!(config.hosts[0].name, "Alice");
        assert_eq!(config.hosts[0].cert_sha256, hash('a'));
    }

    #[test]
    fn other_field_validation() {
        let mut config = sample();
        config.version = 2;
        assert_eq!(config.validate(), Err(GroupError::UnsupportedVersion(2)));

        let mut config = sample();
        config.name = "\u{7}".into();
        assert_eq!(config.validate(), Err(GroupError::NameInvalid));

        let mut config = sample();
        config.server_cert_pem = "not a certificate".into();
        assert_eq!(config.validate(), Err(GroupError::CertificateInvalid));

        let mut config = sample();
        config.server_key_pem = config.server_cert_pem.clone();
        assert_eq!(config.validate(), Err(GroupError::KeyInvalid));

        let mut config = sample();
        config.channels = vec!["Jeux".into(), String::new()];
        assert_eq!(config.validate(), Err(GroupError::ChannelInvalid));

        let mut config = sample();
        config.discord_webhook = Some("http://exemple.invalid/hook".into());
        assert_eq!(config.validate(), Err(GroupError::WebhookInvalid));
        config.discord_webhook = Some(String::new());
        assert!(config.validate().is_ok());
        assert!(!config.has_discord_webhook());
    }

    #[test]
    fn rank_lookup() {
        let config = sample();
        assert_eq!(config.rank_of(&hash('a')), Some(0));
        assert_eq!(config.rank_of(&hash('B')), Some(1));
        assert_eq!(config.rank_of(&hash('c')), None);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(GROUP_FILE_NAME);
        let config = sample();
        config.save(&path).unwrap();
        assert_eq!(GroupConfig::load(&path).unwrap(), config);
    }

    #[test]
    fn json_without_optional_fields_loads() {
        let config = sample();
        let mut value = serde_json::to_value(&config).unwrap();
        let object = value.as_object_mut().unwrap();
        let _ = object.remove("channels");
        let _ = object.remove("discord_webhook");
        let bytes = serde_json::to_vec(&value).unwrap();
        let back = GroupConfig::from_json(&bytes).unwrap();
        assert!(back.channels.is_empty());
        assert_eq!(back.discord_webhook, None);
    }

    #[test]
    fn malformed_file_error_never_quotes_content() {
        let config = sample();
        let mut value = serde_json::to_value(&config).unwrap();
        // A secret where a number is expected: serde_json would normally
        // quote it in the message.
        value["version"] = serde_json::Value::String(config.duckdns_token.clone());
        let err = GroupConfig::from_json(&serde_json::to_vec(&value).unwrap()).unwrap_err();
        assert_eq!(err.code(), "file_malformed");
        assert!(!err.to_string().contains(&config.duckdns_token));
    }

    #[test]
    fn oversized_file_is_refused() {
        let bytes = vec![b' '; usize::try_from(MAX_FILE_BYTES).unwrap() + 1];
        assert_eq!(GroupConfig::from_json(&bytes), Err(GroupError::TooLarge));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(GROUP_FILE_NAME);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(GroupConfig::load(&path), Err(GroupError::TooLarge));
    }

    #[test]
    fn sha256_hex_known_value() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
