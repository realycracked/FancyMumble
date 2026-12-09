//! TLS-encrypted TCP transport for Mumble control messages.
//!
//! Mumble uses TLS 1.2+ for its TCP control channel. This module handles
//! connecting, framing, and sending/receiving [`ControlMessage`]s.
//!
//! Which server certificates the handshake accepts is decided by
//! [`ServerCertPolicy`]; see [`crate::transport::server_trust`].

use std::sync::Arc;

use bytes::BytesMut;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tracing::{debug, trace, warn};

use crate::error::{Error, Result};
use crate::message::ControlMessage;
use crate::transport::codec;
use crate::transport::server_trust::{self, Refusal, ServerCertPolicy};

/// Configuration for establishing a TCP connection to a Mumble server.
#[derive(Debug, Clone)]
pub struct TcpConfig {
    /// Hostname or IP address of the Mumble server.
    pub server_host: String,
    /// TCP port the server listens on (default 64738).
    pub server_port: u16,
    /// How the server's TLS certificate is checked. Defaults to trust on
    /// first use with nothing pinned, which refuses a self-signed server
    /// until the user has agreed to its fingerprint.
    pub server_trust: ServerCertPolicy,
    /// Optional PEM-encoded client certificate chain for user registration.
    /// When present, these are sent during the TLS handshake.
    pub client_cert_pem: Option<Vec<u8>>,
    /// Optional PEM-encoded private key matching `client_cert_pem`.
    pub client_key_pem: Option<Vec<u8>>,
}

impl Default for TcpConfig {
    fn default() -> Self {
        Self {
            server_host: "localhost".into(),
            server_port: 64738,
            server_trust: ServerCertPolicy::default(),
            client_cert_pem: None,
            client_key_pem: None,
        }
    }
}

/// A connected TCP transport split into independent read/write halves.
pub struct TcpTransport {
    stream: TlsStream<TcpStream>,
    read_buf: BytesMut,
}

impl std::fmt::Debug for TcpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TcpTransport").finish_non_exhaustive()
    }
}

impl TcpTransport {
    /// Connect to a Mumble server over TLS.
    ///
    /// Fails with [`Error::UntrustedServer`] when the server's certificate is
    /// not one [`TcpConfig::server_trust`] accepts; that error carries the
    /// fingerprint the server presented.
    pub async fn connect(config: &TcpConfig) -> Result<Self> {
        let addr = format!("{}:{}", config.server_host, config.server_port);
        debug!(addr = %addr, "connecting TCP");

        // Bound the TCP connect: an unreachable host would otherwise hang on the
        // OS default (tens of seconds), stalling automatic reconnect retries.
        let tcp_stream = match tokio::time::timeout(
            std::time::Duration::from_secs(10),
            TcpStream::connect(&addr),
        )
        .await
        {
            Ok(res) => res?,
            Err(_) => return Err(Error::Other(format!("connection to {addr} timed out"))),
        };

        // Tunnelled audio is a 20 ms frame per write. Without this, Nagle holds a
        // frame until the server ACKs the previous one, which on a LAN is the
        // difference between 20 ms and a round trip. Both Starling and murmur set
        // it on their side; the client never did.
        if let Err(e) = tcp_stream.set_nodelay(true) {
            warn!(error = %e, "could not disable Nagle on the control stream");
        }

        let (tls_config, refusal) = build_tls_config(
            &config.server_trust,
            config.client_cert_pem.as_deref(),
            config.client_key_pem.as_deref(),
        )?;
        let connector = TlsConnector::from(Arc::new(tls_config));

        let server_name = match rustls::pki_types::ServerName::try_from(config.server_host.clone())
        {
            Ok(name) => name,
            Err(_) => {
                let ip: std::net::IpAddr = config.server_host.parse().map_err(|e| {
                    Error::Other(format!(
                        "invalid server address '{}': {e}",
                        config.server_host
                    ))
                })?;
                rustls::pki_types::ServerName::IpAddress(ip.into())
            }
        };

        let tls_stream = match connector.connect(server_name, tcp_stream).await {
            Ok(stream) => stream,
            // rustls only reports that the certificate was refused. The
            // verifier kept the reason, fingerprints included, and that is
            // what the caller needs in order to ask the user.
            Err(error) => {
                return Err(match refusal.take() {
                    Some(untrusted) => Error::UntrustedServer(untrusted),
                    None => Error::Io(error),
                });
            }
        };
        debug!("TLS handshake complete");

        Ok(Self {
            stream: tls_stream,
            read_buf: BytesMut::with_capacity(8192),
        })
    }

    /// Send a single control message.
    pub async fn send(&mut self, msg: &ControlMessage) -> Result<()> {
        let frame = codec::encode(msg)?;
        self.stream.write_all(&frame).await?;
        self.stream.flush().await?;
        trace!("sent TCP message");
        Ok(())
    }

    /// Receive the next control message (blocks until a full frame arrives).
    pub async fn recv(&mut self) -> Result<ControlMessage> {
        loop {
            if let Some(msg) = codec::decode(&mut self.read_buf)? {
                return Ok(msg);
            }

            let n = self.stream.read_buf(&mut self.read_buf).await?;
            if n == 0 {
                return Err(Error::ConnectionClosed);
            }
        }
    }

    /// Split into independent reader and writer, suitable for concurrent use
    /// in separate tasks.
    pub fn split(self) -> (TcpReader, TcpWriter) {
        let (read_half, write_half) = tokio::io::split(self.stream);
        (
            TcpReader {
                reader: read_half,
                read_buf: self.read_buf,
            },
            TcpWriter { writer: write_half },
        )
    }
}

/// Read half of a split TCP transport.
pub struct TcpReader {
    reader: tokio::io::ReadHalf<TlsStream<TcpStream>>,
    read_buf: BytesMut,
}

impl std::fmt::Debug for TcpReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TcpReader").finish_non_exhaustive()
    }
}

impl TcpReader {
    /// Receive the next control message from the server.
    pub async fn recv(&mut self) -> Result<ControlMessage> {
        loop {
            if let Some(msg) = codec::decode(&mut self.read_buf)? {
                return Ok(msg);
            }

            let n = self.reader.read_buf(&mut self.read_buf).await?;
            if n == 0 {
                return Err(Error::ConnectionClosed);
            }
        }
    }
}

/// Write half of a split TCP transport.
pub struct TcpWriter {
    writer: tokio::io::WriteHalf<TlsStream<TcpStream>>,
}

impl std::fmt::Debug for TcpWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TcpWriter").finish_non_exhaustive()
    }
}

impl TcpWriter {
    /// Send a single control message over the TCP transport.
    pub async fn send(&mut self, msg: &ControlMessage) -> Result<()> {
        let frame = codec::encode(msg)?;
        self.writer.write_all(&frame).await?;
        self.writer.flush().await?;
        trace!("sent TCP message");
        Ok(())
    }
}

// -- TLS configuration ---------------------------------------------

fn build_tls_config(
    server_trust: &ServerCertPolicy,
    client_cert_pem: Option<&[u8]>,
    client_key_pem: Option<&[u8]>,
) -> Result<(rustls::ClientConfig, Refusal)> {
    let provider = server_trust::crypto_provider();
    let (verifier, refusal) = server_trust::verifier_for(server_trust, &provider)?;

    // The verifier is the whole certificate decision, public authorities
    // included, so it replaces the root store rather than sitting beside it.
    let builder_with_roots = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier);

    // Attach client certificate if provided.
    let config = match (client_cert_pem, client_key_pem) {
        (Some(cert_pem), Some(key_pem)) => {
            let certs: Vec<_> = rustls_pemfile::certs(&mut &*cert_pem)
                .filter_map(std::result::Result::ok)
                .collect();
            let key = rustls_pemfile::private_key(&mut &*key_pem)
                .map_err(|e| Error::Other(format!("failed to parse client key PEM: {e}")))?
                .ok_or_else(|| Error::Other("no private key found in PEM data".into()))?;

            builder_with_roots
                .with_client_auth_cert(certs, key)
                .map_err(|e| Error::Other(format!("failed to set client auth cert: {e}")))?
        }
        _ => builder_with_roots.with_no_client_auth(),
    };

    Ok((config, refusal))
}
