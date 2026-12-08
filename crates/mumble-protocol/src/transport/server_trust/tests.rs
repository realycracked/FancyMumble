//! Tests for the trust-on-first-use rules.
//!
//! The handshake tests run a real TLS server on a loopback port, so what is
//! checked is what rustls actually does with the verifier, not a model of it.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};

use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use super::*;
use crate::error::Error;
use crate::transport::tcp::{TcpConfig, TcpTransport};

// -- Fingerprints and decisions ------------------------------------

#[test]
fn fingerprint_is_uppercase_hex_with_colons() {
    // SHA-256 of the empty string.
    assert_eq!(
        fingerprint(b""),
        "E3:B0:C4:42:98:FC:1C:14:9A:FB:F4:C8:99:6F:B9:24:27:AE:41:E4:64:9B:93:4C:A4:95:99:1B:78:52:B8:55"
    );
}

#[test]
fn a_computed_fingerprint_is_already_canonical() {
    let computed = fingerprint(b"any certificate");
    assert_eq!(normalize_fingerprint(&computed), Some(computed));
}

#[test]
fn normalizing_upper_cases_and_trims() {
    let lower = ["ab"; 32].join(":");
    assert_eq!(
        normalize_fingerprint(&format!("  {lower}\n")),
        Some(["AB"; 32].join(":"))
    );
}

#[test]
fn anything_that_is_not_32_hex_bytes_is_not_a_fingerprint() {
    for bad in [
        String::new(),
        "not-a-fingerprint".to_owned(),
        ["AB"; 31].join(":"),
        ["AB"; 33].join(":"),
        ["AB"; 32].join(""),
        ["AB"; 32].join("-"),
        ["GG"; 32].join(":"),
        ["ABC"; 32].join(":"),
        format!("{}:", ["AB"; 32].join(":")),
        // The separator of the error format must never get through.
        format!("{}|", ["AB"; 32].join(":")),
    ] {
        assert_eq!(normalize_fingerprint(&bad), None, "{bad:?}");
    }
}

#[test]
fn first_contact_is_unknown() {
    assert_eq!(
        decide(None, "AA:BB"),
        TrustDecision::Untrusted(UntrustedServer::Unknown {
            presented: "AA:BB".to_owned()
        })
    );
}

#[test]
fn same_fingerprint_is_trusted_whatever_the_case() {
    assert_eq!(decide(Some("aa:bb"), "AA:BB"), TrustDecision::Trusted);
}

#[test]
fn different_fingerprint_is_reported_as_changed() {
    assert_eq!(
        decide(Some("AA:BB"), "CC:DD"),
        TrustDecision::Untrusted(UntrustedServer::Changed {
            expected: "AA:BB".to_owned(),
            presented: "CC:DD".to_owned()
        })
    );
}

#[test]
fn error_text_can_be_split_by_the_interface() {
    let unknown = UntrustedServer::Unknown {
        presented: "AA:BB".to_owned(),
    };
    assert_eq!(unknown.to_string(), "CERT_UNKNOWN|AA:BB");
    assert_eq!(unknown.presented(), "AA:BB");

    let changed = UntrustedServer::Changed {
        expected: "AA:BB".to_owned(),
        presented: "CC:DD".to_owned(),
    };
    assert_eq!(changed.to_string(), "CERT_CHANGED|AA:BB|CC:DD");
    assert_eq!(changed.presented(), "CC:DD");
}

#[test]
fn the_default_policy_trusts_nothing_in_advance() {
    assert_eq!(
        ServerCertPolicy::default(),
        ServerCertPolicy::TrustOnFirstUse { pinned: None }
    );
    assert_eq!(
        TcpConfig::default().server_trust,
        ServerCertPolicy::TrustOnFirstUse { pinned: None }
    );
}

// -- Stored fingerprints -------------------------------------------

/// A directory of this test's own, removed when the value is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fancy-server-trust-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn some_fingerprint(byte: &str) -> String {
    [byte; 32].join(":")
}

#[test]
fn trusted_fingerprint_is_remembered_per_host_and_port() {
    let dir = TempDir::new();
    let store = KnownServers::at(dir.file("known_servers.json"));
    let stored = some_fingerprint("AB");

    assert_eq!(store.get("Example.org", 64738), None);
    store.trust("Example.org", 64738, &stored).expect("store");

    // Same server, different case: found.
    assert_eq!(store.get("example.org", 64738), Some(stored.clone()));
    // Another port is another server.
    assert_eq!(store.get("example.org", 64739), None);
    // And it survives being read by a fresh handle on the same file.
    let reopened = KnownServers::at(dir.file("known_servers.json"));
    assert_eq!(reopened.get("example.org", 64738), Some(stored));
}

#[test]
fn trusting_again_replaces_the_fingerprint_and_keeps_other_servers() {
    let dir = TempDir::new();
    let store = KnownServers::at(dir.file("known_servers.json"));
    store
        .trust("one.example", 64738, &some_fingerprint("AA"))
        .expect("store");
    store
        .trust("two.example", 64738, &some_fingerprint("BB"))
        .expect("store");

    store
        .trust("one.example", 64738, &some_fingerprint("CC"))
        .expect("replace");

    assert_eq!(
        store.get("one.example", 64738),
        Some(some_fingerprint("CC"))
    );
    assert_eq!(
        store.get("two.example", 64738),
        Some(some_fingerprint("BB"))
    );
}

#[test]
fn a_fingerprint_is_stored_in_canonical_form() {
    let dir = TempDir::new();
    let store = KnownServers::at(dir.file("known_servers.json"));

    store
        .trust("example.org", 64738, &some_fingerprint("ab"))
        .expect("store");

    assert_eq!(
        store.get("example.org", 64738),
        Some(some_fingerprint("AB"))
    );
}

#[test]
fn a_malformed_fingerprint_is_refused_and_nothing_is_written() {
    let dir = TempDir::new();
    let path = dir.file("known_servers.json");
    let store = KnownServers::at(&path);

    let error = store
        .trust("example.org", 64738, "CERT_UNKNOWN|AA:BB")
        .expect_err("not a fingerprint");

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(!path.exists());
}

#[test]
fn writing_leaves_no_temporary_file_behind() {
    let dir = TempDir::new();
    let store = KnownServers::at(dir.file("known_servers.json"));

    store
        .trust("example.org", 64738, &some_fingerprint("AB"))
        .expect("store");

    let names: Vec<_> = std::fs::read_dir(&dir.0)
        .expect("list")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(names, ["known_servers.json"]);
}

#[test]
fn the_store_creates_its_directory() {
    let dir = TempDir::new();
    let store = KnownServers::at(dir.file("not/yet/there/known_servers.json"));

    store
        .trust("example.org", 64738, &some_fingerprint("AB"))
        .expect("store");

    assert_eq!(
        store.get("example.org", 64738),
        Some(some_fingerprint("AB"))
    );
}

#[test]
fn corrupted_store_is_treated_as_empty_instead_of_crashing() {
    let dir = TempDir::new();
    let path = dir.file("known_servers.json");
    std::fs::write(&path, b"{ this is not json").expect("write");
    let store = KnownServers::at(&path);

    assert_eq!(store.get("example.org", 64738), None);
    store
        .trust("example.org", 64738, &some_fingerprint("AB"))
        .expect("store");
    assert_eq!(
        store.get("example.org", 64738),
        Some(some_fingerprint("AB"))
    );
}

#[test]
fn a_stored_value_that_is_not_a_fingerprint_is_ignored() {
    let dir = TempDir::new();
    let path = dir.file("known_servers.json");
    let good = some_fingerprint("AB");
    std::fs::write(
        &path,
        format!(r#"{{"bad.example:64738":"oops","good.example:64738":"{good}"}}"#),
    )
    .expect("write");
    let store = KnownServers::at(&path);

    // Unknown again, so the user is asked rather than shown a bogus "changed".
    assert_eq!(store.get("bad.example", 64738), None);
    assert_eq!(store.get("good.example", 64738), Some(good));
}

// -- Real handshakes ------------------------------------------------

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// A certificate with its private key, as a server needs them.
struct Identity {
    cert: CertificateDer<'static>,
    key: KeyPair,
}

impl Identity {
    fn self_signed(name: &str) -> Self {
        let certified =
            rcgen::generate_simple_self_signed(vec![name.to_owned()]).expect("certificate");
        Self {
            cert: certified.cert.der().clone(),
            key: certified.key_pair,
        }
    }

    fn fingerprint(&self) -> String {
        fingerprint(self.cert.as_ref())
    }

    fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.serialize_der()))
    }
}

/// Run a TLS server on a loopback port that completes one handshake.
async fn serve(config: rustls::ServerConfig) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local address");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    drop(tokio::spawn(async move {
        if let Ok((socket, _)) = listener.accept().await {
            // Whether the client goes through with it is the client's test.
            let _ = acceptor.accept(socket).await;
        }
    }));
    addr
}

/// A server presenting `identity`, with the private key that belongs to it.
async fn serve_identity(identity: &Identity) -> SocketAddr {
    let config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![identity.cert.clone()], identity.private_key())
        .expect("server certificate");
    serve(config).await
}

/// Hands out a certificate together with a key that is not its own.
#[derive(Debug)]
struct Impersonator(Arc<CertifiedKey>);

impl ResolvesServerCert for Impersonator {
    fn resolve(&self, _client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

/// A server presenting `victim`'s certificate while holding only `own` key,
/// which is all someone who copied a public certificate can do.
async fn serve_stolen_certificate(victim: &Identity, own: &Identity) -> SocketAddr {
    let signing_key = provider()
        .key_provider
        .load_private_key(own.private_key())
        .expect("signing key");
    let forged = CertifiedKey::new(vec![victim.cert.clone()], signing_key);
    let config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(Impersonator(Arc::new(forged))));
    serve(config).await
}

fn config_for(addr: SocketAddr, server_trust: ServerCertPolicy) -> TcpConfig {
    TcpConfig {
        server_host: addr.ip().to_string(),
        server_port: addr.port(),
        server_trust,
        client_cert_pem: None,
        client_key_pem: None,
    }
}

fn pinned(fingerprint: String) -> ServerCertPolicy {
    ServerCertPolicy::TrustOnFirstUse {
        pinned: Some(fingerprint),
    }
}

#[tokio::test]
async fn unknown_server_is_refused_and_its_fingerprint_reported() {
    let server = Identity::self_signed("127.0.0.1");
    let addr = serve_identity(&server).await;

    let error = TcpTransport::connect(&config_for(addr, ServerCertPolicy::default()))
        .await
        .expect_err("an unknown server must not be accepted without consent");

    match error {
        Error::UntrustedServer(UntrustedServer::Unknown { presented }) => {
            assert_eq!(presented, server.fingerprint());
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[tokio::test]
async fn the_refusal_reads_as_the_error_the_interface_parses() {
    let server = Identity::self_signed("127.0.0.1");
    let addr = serve_identity(&server).await;

    let error = TcpTransport::connect(&config_for(addr, ServerCertPolicy::default()))
        .await
        .expect_err("refused");

    assert_eq!(
        error.to_string(),
        format!("CERT_UNKNOWN|{}", server.fingerprint())
    );
}

#[tokio::test]
async fn server_presenting_the_pinned_fingerprint_is_accepted() {
    let server = Identity::self_signed("127.0.0.1");
    let addr = serve_identity(&server).await;

    let connected = TcpTransport::connect(&config_for(addr, pinned(server.fingerprint()))).await;

    assert!(connected.is_ok(), "{:?}", connected.err());
}

#[tokio::test]
async fn a_pin_stored_in_lower_case_still_matches() {
    let server = Identity::self_signed("127.0.0.1");
    let addr = serve_identity(&server).await;

    let connected = TcpTransport::connect(&config_for(
        addr,
        pinned(server.fingerprint().to_ascii_lowercase()),
    ))
    .await;

    assert!(connected.is_ok(), "{:?}", connected.err());
}

#[tokio::test]
async fn changed_fingerprint_is_refused_with_both_fingerprints() {
    let server = Identity::self_signed("127.0.0.1");
    let addr = serve_identity(&server).await;
    let remembered = some_fingerprint("00");

    let error = TcpTransport::connect(&config_for(addr, pinned(remembered.clone())))
        .await
        .expect_err("a different certificate must be refused");

    match error {
        Error::UntrustedServer(UntrustedServer::Changed {
            expected,
            presented,
        }) => {
            assert_eq!(expected, remembered);
            assert_eq!(presented, server.fingerprint());
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[tokio::test]
async fn pinned_certificate_served_without_its_private_key_is_refused() {
    let victim = Identity::self_signed("127.0.0.1");
    let attacker = Identity::self_signed("127.0.0.1");
    let addr = serve_stolen_certificate(&victim, &attacker).await;

    let error = TcpTransport::connect(&config_for(addr, pinned(victim.fingerprint())))
        .await
        .expect_err("the handshake signature does not match the certificate");

    // The certificate itself is the trusted one, so this is not a trust
    // question to put to the user: the handshake is simply invalid.
    assert!(
        !matches!(error, Error::UntrustedServer(_)),
        "unexpected error: {error:?}"
    );
}

#[tokio::test]
async fn insecure_mode_accepts_an_unknown_certificate() {
    let server = Identity::self_signed("127.0.0.1");
    let addr = serve_identity(&server).await;

    let connected =
        TcpTransport::connect(&config_for(addr, ServerCertPolicy::InsecureAcceptAny)).await;

    assert!(connected.is_ok(), "{:?}", connected.err());
}

#[tokio::test]
async fn insecure_mode_still_verifies_the_handshake_signature() {
    let victim = Identity::self_signed("127.0.0.1");
    let attacker = Identity::self_signed("127.0.0.1");
    let addr = serve_stolen_certificate(&victim, &attacker).await;

    let connected =
        TcpTransport::connect(&config_for(addr, ServerCertPolicy::InsecureAcceptAny)).await;

    assert!(connected.is_err());
}

/// A private certificate authority and a `localhost` certificate it issued.
struct IssuedIdentity {
    roots: Arc<RootCertStore>,
    server: Identity,
}

fn issue_localhost_certificate() -> IssuedIdentity {
    let authority_key = KeyPair::generate().expect("authority key");
    let mut authority_params =
        CertificateParams::new(Vec::<String>::new()).expect("authority parameters");
    authority_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let authority = authority_params
        .self_signed(&authority_key)
        .expect("authority certificate");

    let server_key = KeyPair::generate().expect("server key");
    let server_cert = CertificateParams::new(vec!["localhost".to_owned()])
        .expect("server parameters")
        .signed_by(&server_key, &authority, &authority_key)
        .expect("server certificate");

    let mut roots = RootCertStore::empty();
    roots.add(authority.der().clone()).expect("root");
    IssuedIdentity {
        roots: Arc::new(roots),
        server: Identity {
            cert: server_cert.der().clone(),
            key: server_key,
        },
    }
}

/// Handshake with `verifier` against the server at `addr`, as `localhost`.
async fn handshake_as_localhost(addr: SocketAddr, verifier: PinnedServerVerifier) -> bool {
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    let socket = TcpStream::connect(addr).await.expect("connect");
    let name = ServerName::try_from("localhost").expect("server name");
    TlsConnector::from(Arc::new(config))
        .connect(name, socket)
        .await
        .is_ok()
}

#[tokio::test]
async fn publicly_valid_certificate_needs_no_pin() {
    let issued = issue_localhost_certificate();
    let addr = serve_identity(&issued.server).await;
    let verifier = PinnedServerVerifier::with_roots(None, Arc::clone(&issued.roots), &provider())
        .expect("verifier");
    let refusal = verifier.refusal();

    assert!(handshake_as_localhost(addr, verifier).await);
    assert_eq!(refusal.take(), None);
}

#[tokio::test]
async fn certificate_from_an_authority_nobody_trusts_is_unknown() {
    let issued = issue_localhost_certificate();
    let unrelated = issue_localhost_certificate();
    let addr = serve_identity(&issued.server).await;
    let verifier =
        PinnedServerVerifier::with_roots(None, Arc::clone(&unrelated.roots), &provider())
            .expect("verifier");
    let refusal = verifier.refusal();

    assert!(!handshake_as_localhost(addr, verifier).await);
    assert_eq!(
        refusal.take(),
        Some(UntrustedServer::Unknown {
            presented: issued.server.fingerprint()
        })
    );
}

#[tokio::test]
async fn a_pin_is_not_overridden_by_a_publicly_valid_certificate() {
    let issued = issue_localhost_certificate();
    let addr = serve_identity(&issued.server).await;
    let remembered = some_fingerprint("00");
    let verifier = PinnedServerVerifier::with_roots(
        Some(remembered.clone()),
        Arc::clone(&issued.roots),
        &provider(),
    )
    .expect("verifier");
    let refusal = verifier.refusal();

    assert!(!handshake_as_localhost(addr, verifier).await);
    assert_eq!(
        refusal.take(),
        Some(UntrustedServer::Changed {
            expected: remembered,
            presented: issued.server.fingerprint()
        })
    );
}
