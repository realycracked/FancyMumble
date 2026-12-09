//! Trust in the server's TLS certificate ("trust on first use").
//!
//! Most Mumble servers present a self-signed certificate, which no public
//! certificate authority can vouch for. Accepting any certificate, as this
//! client used to, lets whoever sits on the network path read and rewrite the
//! whole control stream, passwords included.
//!
//! The model here is the one SSH uses instead:
//!
//! 1. A server whose certificate the public authorities validate is accepted
//!    as it is, and nothing is remembered about it.
//! 2. Any other server is refused on first contact with
//!    [`UntrustedServer::Unknown`], which carries the SHA-256 fingerprint of
//!    what it presented. The user decides; on a yes the fingerprint is stored
//!    in [`KnownServers`] and the connection is made again.
//! 3. From then on that server is accepted only while it presents the stored
//!    fingerprint. Anything else is refused with [`UntrustedServer::Changed`],
//!    which names both fingerprints, and only an explicit replacement of the
//!    stored one lets the connection through.
//!
//! A stored fingerprint is the whole decision for its server: once the user
//! has pinned one, a different certificate is refused even if a public
//! authority signed it.
//!
//! Whatever the certificate, the handshake signature is always checked against
//! the key inside it. A fingerprint only identifies a certificate, and
//! certificates are public: without that check anyone could replay a pinned
//! certificate without holding its private key.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest as _, Sha256};
use tracing::warn;

/// File name of the [`KnownServers`] store, in the application's config
/// directory. Shared by every client built on this crate, so a server trusted
/// in one is trusted in the others.
pub const KNOWN_SERVERS_FILE: &str = "known_servers.json";

/// Number of bytes in a SHA-256 fingerprint.
const FINGERPRINT_BYTES: usize = 32;

/// Upper-case hexadecimal digits, indexed by nibble.
const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// The SHA-256 fingerprint of a DER-encoded certificate.
///
/// Written the way certificate tools print it: 32 upper-case hexadecimal
/// bytes separated by colons (`AB:CD:...`).
pub fn fingerprint(certificate_der: &[u8]) -> String {
    let digest = Sha256::digest(certificate_der);
    let mut text = String::with_capacity(FINGERPRINT_BYTES * 3);
    for (index, byte) in digest.iter().enumerate() {
        if index > 0 {
            text.push(':');
        }
        text.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(HEX_DIGITS[usize::from(byte & 0x0F)]));
    }
    text
}

/// Check that `text` is a SHA-256 fingerprint and return its canonical form.
///
/// A fingerprint is exactly 32 hexadecimal bytes separated by colons. The
/// canonical form is upper-case, which is what [`fingerprint`] produces.
/// `None` for anything else, so nothing but a fingerprint ever reaches the
/// store or the verifier.
pub fn normalize_fingerprint(text: &str) -> Option<String> {
    let text = text.trim();
    let mut bytes = 0_usize;
    for part in text.split(':') {
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        bytes += 1;
    }
    (bytes == FINGERPRINT_BYTES).then(|| text.to_ascii_uppercase())
}

/// Why a server's certificate was refused.
///
/// The text form is deliberately trivial to split, because the interface has
/// to show the fingerprints to the user: `CERT_UNKNOWN|<presented>` or
/// `CERT_CHANGED|<expected>|<presented>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UntrustedServer {
    /// First contact: nothing is stored for this server, and the public
    /// certificate authorities do not vouch for what it presented.
    Unknown {
        /// Fingerprint of the certificate the server presented.
        presented: String,
    },
    /// The server presented a different certificate from the one the user
    /// agreed to. Either the server was reinstalled, or someone is in between.
    Changed {
        /// Fingerprint stored when the user last trusted this server.
        expected: String,
        /// Fingerprint of the certificate the server presented this time.
        presented: String,
    },
}

impl UntrustedServer {
    /// Fingerprint of the certificate the server presented.
    pub fn presented(&self) -> &str {
        match self {
            Self::Unknown { presented } | Self::Changed { presented, .. } => presented,
        }
    }
}

impl fmt::Display for UntrustedServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { presented } => write!(f, "CERT_UNKNOWN|{presented}"),
            Self::Changed {
                expected,
                presented,
            } => write!(f, "CERT_CHANGED|{expected}|{presented}"),
        }
    }
}

impl std::error::Error for UntrustedServer {}

/// Outcome of comparing the stored fingerprint with the presented one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustDecision {
    /// The presented fingerprint is the stored one.
    Trusted,
    /// The presented fingerprint is not one the user agreed to.
    Untrusted(UntrustedServer),
}

/// Compare the fingerprint stored for a server with the one it presented.
///
/// The comparison ignores case, so a fingerprint typed or stored in lower
/// case still matches.
pub fn decide(expected: Option<&str>, presented: &str) -> TrustDecision {
    match expected {
        Some(expected) if expected.eq_ignore_ascii_case(presented) => TrustDecision::Trusted,
        Some(expected) => TrustDecision::Untrusted(UntrustedServer::Changed {
            expected: expected.to_owned(),
            presented: presented.to_owned(),
        }),
        None => TrustDecision::Untrusted(UntrustedServer::Unknown {
            presented: presented.to_owned(),
        }),
    }
}

/// How the server's TLS certificate is checked when connecting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerCertPolicy {
    /// Trust on first use, the default and the only policy meant for users.
    ///
    /// With `pinned` set, the server is accepted only if it presents exactly
    /// that fingerprint. Without it, the server is accepted only if the public
    /// certificate authorities validate its certificate. Every other case
    /// fails with [`crate::error::Error::UntrustedServer`].
    TrustOnFirstUse {
        /// Fingerprint the user agreed to for this server, if any.
        pinned: Option<String>,
    },
    /// Accept whatever certificate the server presents.
    ///
    /// This gives no protection against an attacker on the network path. It
    /// exists for integration tests that talk to a throw-away server, and
    /// must never be reached from a user-facing code path without the user
    /// having asked for it. The handshake signature is still verified.
    InsecureAcceptAny,
}

impl Default for ServerCertPolicy {
    fn default() -> Self {
        Self::TrustOnFirstUse { pinned: None }
    }
}

// -- Stored fingerprints -------------------------------------------

/// Serialises read-modify-write cycles on the store within this process.
static STORE_WRITE: Mutex<()> = Mutex::new(());

/// The key a server is stored under: lower-cased host, then the port.
fn server_key(host: &str, port: u16) -> String {
    format!("{}:{port}", host.trim().to_ascii_lowercase())
}

/// The fingerprints the user agreed to, one per `host:port`, in a JSON file.
///
/// The file is read on every lookup rather than cached: it is a handful of
/// lines, it is consulted once per connection, and a cache would be one more
/// thing to keep consistent with what is on disk.
#[derive(Debug, Clone)]
pub struct KnownServers {
    path: PathBuf,
}

impl KnownServers {
    /// A store backed by the JSON file at `path`. The file need not exist yet.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Everything currently stored.
    ///
    /// A missing file is an empty store. So is an unreadable one, and an entry
    /// that is not a fingerprint is dropped: either way the affected servers
    /// are unknown again and the user is asked, which is the safe direction.
    fn load(&self) -> BTreeMap<String, String> {
        let content = match std::fs::read(&self.path) {
            Ok(content) => content,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return BTreeMap::new(),
            Err(e) => {
                warn!(path = %self.path.display(), error = %e, "could not read the known servers file");
                return BTreeMap::new();
            }
        };
        let stored: BTreeMap<String, String> = match serde_json::from_slice(&content) {
            Ok(stored) => stored,
            Err(e) => {
                warn!(path = %self.path.display(), error = %e, "the known servers file is not valid, ignoring it");
                return BTreeMap::new();
            }
        };
        stored
            .into_iter()
            .filter_map(|(server, stored)| Some((server, normalize_fingerprint(&stored)?)))
            .collect()
    }

    /// The fingerprint stored for `host:port`, if the user trusted one.
    pub fn get(&self, host: &str, port: u16) -> Option<String> {
        self.load().remove(&server_key(host, port))
    }

    /// Remember `fingerprint` as the one to expect from `host:port`.
    ///
    /// Replaces whatever was stored for that server. Fails with
    /// [`io::ErrorKind::InvalidInput`] when `fingerprint` is not a SHA-256
    /// fingerprint, and with the underlying error when the file cannot be
    /// written; the previous file is left intact in both cases.
    pub fn trust(&self, host: &str, port: u16, fingerprint: &str) -> io::Result<()> {
        let fingerprint = normalize_fingerprint(fingerprint).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a SHA-256 certificate fingerprint",
            )
        })?;
        let _guard = STORE_WRITE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut servers = self.load();
        let _previous = servers.insert(server_key(host, port), fingerprint);
        let content = serde_json::to_vec_pretty(&servers).map_err(io::Error::other)?;
        write_atomically(&self.path, &content)
    }
}

/// Write to a temporary file, then rename it over the target.
///
/// A rename within one directory is atomic, so the file is never left half
/// written if the application is killed at the wrong moment.
fn write_atomically(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

// -- TLS verification ----------------------------------------------

/// Where a verifier leaves the reason it refused a certificate.
///
/// rustls reports a refused certificate as an opaque handshake error. The
/// verifier writes the typed reason here, and whoever drove the handshake
/// takes it back out to return a proper [`UntrustedServer`].
#[derive(Debug, Clone, Default)]
pub struct Refusal(Arc<Mutex<Option<UntrustedServer>>>);

impl Refusal {
    /// Record why the certificate was refused.
    fn set(&self, untrusted: UntrustedServer) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(untrusted);
    }

    /// Take the recorded reason, leaving nothing behind.
    ///
    /// `None` when the verifier did not refuse the certificate, in which case
    /// a failed handshake failed for some other reason.
    pub fn take(&self) -> Option<UntrustedServer> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// The crypto provider TLS connections use.
///
/// The process-wide default when the application installed one, and the
/// `ring` provider this crate is built with otherwise.
pub(crate) fn crypto_provider() -> Arc<CryptoProvider> {
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::ring::default_provider()))
}

/// Build the verifier that enforces `policy`, and the slot it reports to.
pub(crate) fn verifier_for(
    policy: &ServerCertPolicy,
    provider: &Arc<CryptoProvider>,
) -> Result<(Arc<dyn ServerCertVerifier>, Refusal), rustls::Error> {
    match policy {
        ServerCertPolicy::TrustOnFirstUse { pinned } => {
            let verifier = PinnedServerVerifier::new(pinned.clone(), provider)?;
            let refusal = verifier.refusal();
            Ok((Arc::new(verifier), refusal))
        }
        ServerCertPolicy::InsecureAcceptAny => Ok((
            Arc::new(AcceptAnyServerVerifier {
                algorithms: provider.signature_verification_algorithms,
            }),
            Refusal::default(),
        )),
    }
}

/// TLS verifier implementing [`ServerCertPolicy::TrustOnFirstUse`].
///
/// See the module documentation for the rules. It only ever asserts that a
/// certificate is acceptable; the handshake signature is verified for real.
#[derive(Debug)]
pub struct PinnedServerVerifier {
    expected: Option<String>,
    refusal: Refusal,
    public: Arc<WebPkiServerVerifier>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl PinnedServerVerifier {
    /// A verifier expecting `expected`, falling back to the public
    /// certificate authorities when nothing is pinned.
    pub fn new(
        expected: Option<String>,
        provider: &Arc<CryptoProvider>,
    ) -> Result<Self, rustls::Error> {
        let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        Self::with_roots(expected, Arc::new(roots), provider)
    }

    /// Like [`Self::new`], with `roots` standing in for the public
    /// certificate authorities.
    pub fn with_roots(
        expected: Option<String>,
        roots: Arc<RootCertStore>,
        provider: &Arc<CryptoProvider>,
    ) -> Result<Self, rustls::Error> {
        let public = WebPkiServerVerifier::builder_with_provider(roots, Arc::clone(provider))
            .build()
            .map_err(|e| rustls::Error::General(format!("no certificate authorities: {e}")))?;
        Ok(Self {
            expected,
            refusal: Refusal::default(),
            public,
            algorithms: provider.signature_verification_algorithms,
        })
    }

    /// Shared handle on the reason this verifier refused a certificate.
    pub fn refusal(&self) -> Refusal {
        self.refusal.clone()
    }
}

impl ServerCertVerifier for PinnedServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let presented = fingerprint(end_entity.as_ref());
        let untrusted = match decide(self.expected.as_deref(), &presented) {
            TrustDecision::Trusted => return Ok(ServerCertVerified::assertion()),
            TrustDecision::Untrusted(untrusted) => untrusted,
        };
        // Nothing pinned: a certificate the public authorities validate for
        // this name needs no decision from the user.
        if matches!(untrusted, UntrustedServer::Unknown { .. })
            && let Ok(verified) = self.public.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            )
        {
            return Ok(verified);
        }
        let reason = untrusted.to_string();
        self.refusal.set(untrusted);
        Err(rustls::Error::General(reason))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// TLS verifier implementing [`ServerCertPolicy::InsecureAcceptAny`].
///
/// Any certificate passes, but the server must still prove it holds the
/// matching private key.
#[derive(Debug)]
struct AcceptAnyServerVerifier {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for AcceptAnyServerVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "panic-on-failure is acceptable in test code"
)]
mod tests;
