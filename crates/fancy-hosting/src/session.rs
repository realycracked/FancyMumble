//! One hosting session: from "start hosting" to "stop hosting".
//!
//! [`HostingSession::start`] runs the steps of the design in order:
//!
//! 1. refuse a group without a server password (and any invalid group);
//! 2. write the certificate, key and ini, start `mumble-server`;
//! 3. open port 64738 (TCP + UDP) by UPnP, after removing our own leftovers;
//! 4. ask the box for its public address;
//! 5. shared or private address: publish the Tailscale address if there is
//!    one ([`Mode::Tailscale`]), otherwise fail with
//!    [`HostingError::SharedIp`];
//! 6. point the DuckDNS name at the public address ([`Mode::Internet`]).
//!
//! Any failure after the server started undoes what was done. Stopping
//! removes the port mapping first, then stops the server.

use std::net::{IpAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::task::JoinHandle;

use crate::duckdns::{DnsUpdater, DuckDns};
use crate::group::GroupConfig;
use crate::ini::{self, IniSettings};
use crate::net::{self, IpClass, NetProbe, SystemNet};
use crate::server::{self, LaunchSpec, MumbleServerLauncher, ServerLauncher, ServerProcess};
use crate::upnp::{self, OpenMapping, PortMapper};
use crate::{HostingError, MUMBLE_PORT};

/// Maximum number of users on the server.
pub const MAX_USERS: u32 = 10;

const INI_FILE: &str = "mumble-server.ini";
const CERT_FILE: &str = "server-cert.pem";
const KEY_FILE: &str = "server-key.pem";
const DATABASE_FILE: &str = "mumble-server.sqlite";
const LOG_FILE: &str = "mumble-server.log";
const OUTPUT_LOG_FILE: &str = "mumble-server-output.log";

/// How the group reaches this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Through the box's public address and the UPnP port mapping.
    Internet,
    /// Through Tailscale only: the box's address is shared, so only members
    /// running Tailscale can connect.
    Tailscale,
    /// The box did not open the port by UPnP (UPnP off, or refused). The
    /// server keeps running and DuckDNS gets the address it sees: friends get
    /// in if the port was forwarded by hand, as the host guide explains.
    ManualPort,
}

/// Where the server's files live.
#[derive(Debug, Clone)]
pub struct HostingPaths {
    /// Folder for the ini, certificate, key, database and logs (inside the
    /// application's data folder).
    pub dir: PathBuf,
    /// `mumble-server` chosen by the user, tried before the usual places.
    pub server_exe: Option<PathBuf>,
}

impl HostingPaths {
    /// Paths under `dir`, with the server searched in the usual places.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            server_exe: None,
        }
    }

    /// The generated ini.
    pub fn ini(&self) -> PathBuf {
        self.dir.join(INI_FILE)
    }

    /// The server certificate PEM.
    pub fn cert(&self) -> PathBuf {
        self.dir.join(CERT_FILE)
    }

    /// The server private key PEM.
    pub fn key(&self) -> PathBuf {
        self.dir.join(KEY_FILE)
    }

    /// The server's stdout/stderr.
    pub fn output_log(&self) -> PathBuf {
        self.dir.join(OUTPUT_LOG_FILE)
    }

    fn launch_spec(&self) -> LaunchSpec {
        LaunchSpec {
            ini_path: self.ini(),
            working_dir: self.dir.clone(),
            output_log: self.output_log(),
            port: MUMBLE_PORT,
        }
    }
}

/// The outside world a session talks to. [`HostingSession::start`] uses the
/// real ones; tests pass fakes to [`HostingSession::start_with`].
#[derive(Debug, Clone)]
pub struct Backends {
    /// The box.
    pub mapper: Arc<dyn PortMapper>,
    /// Starts `mumble-server`.
    pub launcher: Arc<dyn ServerLauncher>,
    /// Moves the DuckDNS name.
    pub dns: Arc<dyn DnsUpdater>,
    /// Local address lookups.
    pub net: Arc<dyn NetProbe>,
}

/// This computer hosting the group's server. Call [`HostingSession::stop`]
/// (or [`HostingSession::stop_blocking`] outside a runtime) to end it;
/// dropping it only kills the server and leaves the port mapping to expire.
#[derive(Debug)]
pub struct HostingSession {
    mode: Mode,
    published_ip: Option<IpAddr>,
    hostname: String,
    server: Option<Box<dyn ServerProcess>>,
    mapping: Option<OpenMapping>,
    mapper: Arc<dyn PortMapper>,
    renewal: Option<JoinHandle<()>>,
}

impl HostingSession {
    /// Host with the real server, box, DuckDNS and network.
    pub async fn start(
        config: &GroupConfig,
        paths: &HostingPaths,
        mapper: Arc<dyn PortMapper>,
    ) -> Result<Self, HostingError> {
        check_config(config)?;
        let exe = server::locate_server(paths.server_exe.as_deref())
            .ok_or(HostingError::ServerNotFound)?;
        let dns = DuckDns::new().map_err(HostingError::DuckDnsFailed)?;
        let backends = Backends {
            mapper,
            launcher: Arc::new(MumbleServerLauncher::new(exe)),
            dns: Arc::new(dns),
            net: Arc::new(SystemNet),
        };
        Self::start_with(config, paths, backends).await
    }

    /// Host with the given backends.
    pub async fn start_with(
        config: &GroupConfig,
        paths: &HostingPaths,
        backends: Backends,
    ) -> Result<Self, HostingError> {
        check_config(config)?;
        write_server_files(config, paths)?;
        let launcher = Arc::clone(&backends.launcher);
        let spec = paths.launch_spec();
        let server = tokio::task::spawn_blocking(move || launcher.launch(&spec))
            .await
            .map_err(|e| HostingError::ServerStartFailed(e.to_string()))??;
        let mut session = Self {
            mode: Mode::Internet,
            published_ip: None,
            hostname: config.hostname(),
            server: Some(server),
            mapping: None,
            mapper: Arc::clone(&backends.mapper),
            renewal: None,
        };
        match session.go_online(config, &backends).await {
            Ok(()) => {
                tracing::info!("hosting {} in {:?} mode", session.hostname, session.mode);
                Ok(session)
            }
            Err(e) => {
                tracing::warn!("hosting failed ({}); undoing what was done", e.code());
                if let Err(cleanup) = session.teardown().await {
                    tracing::warn!("cleanup after the failure was incomplete: {cleanup}");
                }
                Err(e)
            }
        }
    }

    /// Steps 3 to 6: port mapping, address check, DuckDNS.
    async fn go_online(
        &mut self,
        config: &GroupConfig,
        backends: &Backends,
    ) -> Result<(), HostingError> {
        let mapper = &*backends.mapper;
        let gateway = match mapper.discover().await {
            Ok(gateway) => gateway,
            Err(e) => {
                return self
                    .go_online_without_upnp(config, backends, e.into())
                    .await;
            }
        };
        let local_ip = backends
            .net
            .local_ip_toward(gateway)
            .map_err(|_| HostingError::LocalIpUnknown)?;
        let removed = upnp::remove_stale(mapper, local_ip).await;
        if removed > 0 {
            tracing::info!("removed {removed} leftover port mapping(s) from an earlier run");
        }
        let mapping = match upnp::open(mapper, SocketAddrV4::new(local_ip, MUMBLE_PORT)).await {
            Ok(mapping) => mapping,
            // Another computer already holds the port on this box: hosting
            // here could never be reached, so that one stays an error.
            Err(upnp::UpnpError::PortTaken) => return Err(HostingError::UpnpPortTaken),
            Err(e) => {
                return self
                    .go_online_without_upnp(config, backends, e.into())
                    .await;
            }
        };
        self.mapping = Some(mapping);

        let external = mapper
            .external_ip()
            .await
            .map_err(|e| HostingError::ExternalIpUnknown(e.to_string()))?;
        let (mode, publish) = match net::classify_ip(external) {
            IpClass::Public => (Mode::Internet, external),
            class => {
                let Some(tailscale) = backends.net.tailscale_ip(gateway) else {
                    return Err(HostingError::SharedIp {
                        external_ip: external,
                        class,
                    });
                };
                tracing::info!("the box's address is not public ({class:?}): Tailscale mode");
                // Behind a shared address the box's mapping leads nowhere:
                // close it rather than leave a port open for nothing.
                if let Err(e) = self.close_mapping().await {
                    tracing::warn!("could not close the unused port mapping: {e}");
                }
                (Mode::Tailscale, IpAddr::V4(tailscale))
            }
        };

        backends
            .dns
            .update(&config.duckdns_domain, &config.duckdns_token, Some(publish))
            .await
            .map_err(HostingError::DuckDnsFailed)?;
        self.mode = mode;
        self.published_ip = Some(publish);
        if let Some(mapping) = self.mapping.filter(|m| m.lease_secs > 0) {
            self.renewal = Some(spawn_renewal(Arc::clone(&backends.mapper), mapping));
        }
        Ok(())
    }

    /// The box would not open the port: keep the server, let DuckDNS take the
    /// address it sees, and report [`Mode::ManualPort`]. The shared-address
    /// check needs the box, so it cannot run here; the UI says so.
    async fn go_online_without_upnp(
        &mut self,
        config: &GroupConfig,
        backends: &Backends,
        why: HostingError,
    ) -> Result<(), HostingError> {
        tracing::warn!(
            "no automatic port opening ({}); hosting with a hand-forwarded port",
            why.code()
        );
        backends
            .dns
            .update(&config.duckdns_domain, &config.duckdns_token, None)
            .await
            .map_err(HostingError::DuckDnsFailed)?;
        self.mode = Mode::ManualPort;
        self.published_ip = None;
        Ok(())
    }

    /// How the group reaches this host.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The address published on DuckDNS.
    pub fn published_ip(&self) -> Option<IpAddr> {
        self.published_ip
    }

    /// `<group>.duckdns.org`.
    pub fn hostname(&self) -> &str {
        &self.hostname
    }

    /// Whether the port is currently mapped on the box.
    pub fn has_port_mapping(&self) -> bool {
        self.mapping.is_some()
    }

    /// Whether the server process is alive.
    pub fn is_server_running(&mut self) -> bool {
        self.server.as_mut().is_some_and(|s| s.is_running())
    }

    /// Stop hosting: remove the port mapping, then stop the server. Both are
    /// attempted even if the first fails.
    pub async fn stop(mut self) -> Result<(), HostingError> {
        let result = self.teardown().await;
        tracing::info!("hosting stopped");
        result
    }

    /// [`HostingSession::stop`] from synchronous code (application exit):
    /// runs on its own thread and runtime, so it is safe on a thread that
    /// must not block on the application's runtime. Gives up after
    /// `timeout`.
    pub fn stop_blocking(self, timeout: Duration) -> Result<(), HostingError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("fancy-hosting-stop".into())
            .spawn(move || {
                let result = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(self.stop()),
                    // Dropping `self` still kills the server.
                    Err(e) => Err(HostingError::StopIncomplete(e.to_string())),
                };
                let _ = tx.send(result);
            });
        if let Err(e) = spawned {
            return Err(HostingError::StopIncomplete(e.to_string()));
        }
        rx.recv_timeout(timeout)
            .unwrap_or_else(|_| Err(HostingError::StopIncomplete("timed out".into())))
    }

    async fn close_mapping(&mut self) -> Result<(), upnp::UpnpError> {
        match self.mapping.take() {
            Some(mapping) => upnp::close(&*self.mapper, &mapping).await,
            None => Ok(()),
        }
    }

    async fn teardown(&mut self) -> Result<(), HostingError> {
        if let Some(task) = self.renewal.take() {
            task.abort();
        }
        let mut problems = Vec::new();
        if let Err(e) = self.close_mapping().await {
            problems.push(format!("port mapping: {e}"));
        }
        if let Some(server) = self.server.take() {
            let stopped = tokio::task::spawn_blocking(move || {
                let mut server = server;
                server.stop()
            })
            .await;
            match stopped {
                Ok(Ok(())) => {}
                Ok(Err(e)) => problems.push(format!("server: {e}")),
                Err(e) => problems.push(format!("server: {e}")),
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(HostingError::StopIncomplete(problems.join("; ")))
        }
    }
}

impl Drop for HostingSession {
    fn drop(&mut self) {
        if let Some(task) = self.renewal.take() {
            task.abort();
        }
        if self.mapping.is_some() {
            tracing::warn!(
                "hosting session dropped without stop(): the port mapping stays until its \
                 lease ends or the next start removes it"
            );
        }
        // `server` drops after this, which kills the process.
    }
}

/// Refuse a group without a password first, then any other invalid field.
fn check_config(config: &GroupConfig) -> Result<(), HostingError> {
    if config.server_password.is_empty() {
        return Err(HostingError::PasswordMissing);
    }
    config.validate().map_err(HostingError::from)
}

/// Certificate, key and ini, all private to the user. The ini names the
/// other files relative to its own folder, which is also the server's working
/// directory: no absolute path, so no user-name accents for the server to
/// misread.
fn write_server_files(config: &GroupConfig, paths: &HostingPaths) -> Result<(), HostingError> {
    let io_err = |e: std::io::Error| HostingError::Io(e.to_string());
    std::fs::create_dir_all(&paths.dir).map_err(io_err)?;
    let welcome = format!("Bienvenue sur le serveur du groupe {}.", config.name);
    let settings = IniSettings {
        port: MUMBLE_PORT,
        password: &config.server_password,
        users: MAX_USERS,
        ssl_cert: Path::new(CERT_FILE),
        ssl_key: Path::new(KEY_FILE),
        database: Path::new(DATABASE_FILE),
        logfile: Path::new(LOG_FILE),
        welcome_text: &welcome,
    };
    let ini_text = ini::render(&settings).map_err(|e| HostingError::Io(e.to_string()))?;
    crate::fsutil::write_private_atomic(&paths.cert(), config.server_cert_pem.as_bytes())
        .map_err(io_err)?;
    crate::fsutil::write_private_atomic(&paths.key(), config.server_key_pem.as_bytes())
        .map_err(io_err)?;
    crate::fsutil::write_private_atomic(&paths.ini(), ini_text.as_bytes()).map_err(io_err)
}

/// Re-add the mapping every [`upnp::RENEW_EVERY`] so the one-hour lease
/// never runs out while hosting. A failed renewal is logged and retried at
/// the next tick.
fn spawn_renewal(mapper: Arc<dyn PortMapper>, mapping: OpenMapping) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(upnp::RENEW_EVERY).await;
            match upnp::renew(&*mapper, &mapping).await {
                Ok(()) => tracing::debug!("port mapping renewed"),
                Err(e) => tracing::warn!("could not renew the port mapping: {e}"),
            }
        }
    })
}

#[cfg(test)]
mod tests;
