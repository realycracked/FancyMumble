//! Opening port 64738 on the box by UPnP IGD, and closing it again.
//!
//! The box talks through [`PortMapper`], a thin trait over the few IGD
//! actions used, so the lease logic here ([`open`], [`renew`], [`close`],
//! [`remove_stale`]) is tested against a fake. [`IgdMapper`] is the real one,
//! on `igd-next`.
//!
//! Every mapping carries the description [`MAPPING_DESCRIPTION`]. That is how
//! a mapping left over by a crash is recognised at the next start: same
//! description, same internal client (this computer).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use igd_next::aio::Gateway;
use igd_next::aio::tokio::Tokio;
use igd_next::{
    AddPortError, GetGenericPortMappingEntryError, PortMappingProtocol, RemovePortError,
    SearchOptions,
};

use crate::BoxFuture;

/// Description of every mapping this crate creates.
pub const MAPPING_DESCRIPTION: &str = "Fancy Mumble";
/// Lease asked for: one hour, renewed every [`RENEW_EVERY`].
pub const LEASE_SECS: u32 = 3600;
/// How often a timed lease is renewed.
pub const RENEW_EVERY: Duration = Duration::from_secs(20 * 60);
/// How long to wait for the box to answer discovery.
pub const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(3);
/// Upper bound on one mapping removal, so quitting the app never hangs on a
/// box that stopped answering.
pub const REMOVE_TIMEOUT: Duration = Duration::from_secs(2);
/// Upper bound on how many existing mappings are scanned for leftovers.
const MAX_SCANNED_ENTRIES: u32 = 128;

/// Transport protocol of a mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Protocol {
    /// TCP (Mumble control channel).
    Tcp,
    /// UDP (Mumble voice).
    Udp,
}

impl Protocol {
    /// Both protocols Mumble needs, in the order they are mapped.
    pub const BOTH: [Self; 2] = [Self::Tcp, Self::Udp];
}

/// One mapping as listed by the box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingEntry {
    /// Protocol.
    pub protocol: Protocol,
    /// Port opened on the Internet side.
    pub external_port: u16,
    /// LAN address the traffic goes to, as the box reports it.
    pub internal_client: String,
    /// Free-form description.
    pub description: String,
}

/// What can go wrong talking to the box.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum UpnpError {
    /// No IGD answered discovery (UPnP off on the box, or no box).
    #[error("no UPnP gateway answered")]
    NoGateway,
    /// UPnP error 725: the box only accepts leases of 0 (permanent).
    #[error("the gateway only accepts permanent leases")]
    OnlyPermanentLeases,
    /// UPnP error 718: the port is already mapped to another computer.
    #[error("the port is already mapped to another computer")]
    PortTaken,
    /// The box answered but refused.
    #[error("the gateway refused: {0}")]
    Refused(String),
    /// The request failed (network, malformed answer, timeout).
    #[error("UPnP request failed: {0}")]
    Request(String),
}

/// The IGD actions this crate uses.
pub trait PortMapper: Send + Sync + std::fmt::Debug {
    /// Find the box; returns its IPv4 address. Must be called first.
    fn discover(&self) -> BoxFuture<'_, Result<Ipv4Addr, UpnpError>>;
    /// `AddPortMapping` with the same external and internal port.
    fn add_mapping<'a>(
        &'a self,
        protocol: Protocol,
        local: SocketAddrV4,
        lease_secs: u32,
        description: &'a str,
    ) -> BoxFuture<'a, Result<(), UpnpError>>;
    /// `DeletePortMapping`. A mapping that no longer exists is not an error.
    fn remove_mapping(
        &self,
        protocol: Protocol,
        external_port: u16,
    ) -> BoxFuture<'_, Result<(), UpnpError>>;
    /// `GetGenericPortMappingEntry`; `Ok(None)` past the end of the table.
    fn mapping_entry(&self, index: u32) -> BoxFuture<'_, Result<Option<MappingEntry>, UpnpError>>;
    /// `GetExternalIPAddress`.
    fn external_ip(&self) -> BoxFuture<'_, Result<IpAddr, UpnpError>>;
}

/// A mapping this crate opened (TCP and UDP on the same port).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenMapping {
    /// Where the traffic goes: this computer, port 64738.
    pub local: SocketAddrV4,
    /// Lease obtained: [`LEASE_SECS`], or 0 on a box that only takes
    /// permanent leases (then nothing needs renewing).
    pub lease_secs: u32,
}

/// Remove mappings left over by an earlier run that did not get to close
/// them: description [`MAPPING_DESCRIPTION`] and internal client `local_ip`.
/// Mappings of other computers are never touched. Returns how many were
/// removed; failures are logged and skipped.
pub async fn remove_stale(mapper: &dyn PortMapper, local_ip: Ipv4Addr) -> usize {
    let ours = local_ip.to_string();
    let mut stale = Vec::new();
    for index in 0..MAX_SCANNED_ENTRIES {
        match mapper.mapping_entry(index).await {
            Ok(Some(entry)) => {
                if entry.description == MAPPING_DESCRIPTION && entry.internal_client == ours {
                    stale.push(entry);
                }
            }
            Ok(None) => break,
            Err(e) => {
                // Many boxes answer the end of the table with an error
                // rather than the specified one: stop scanning.
                tracing::debug!("UPnP mapping scan stopped at {index}: {e}");
                break;
            }
        }
    }
    let mut removed = 0;
    for entry in stale {
        match mapper
            .remove_mapping(entry.protocol, entry.external_port)
            .await
        {
            Ok(()) => removed += 1,
            Err(e) => tracing::warn!(
                "could not remove leftover {:?} mapping on port {}: {e}",
                entry.protocol,
                entry.external_port
            ),
        }
    }
    removed
}

/// Map TCP then UDP on `local.port()` to `local`, asking for [`LEASE_SECS`].
/// A box answering 725 (permanent leases only) is asked again with 0. If UDP
/// fails after TCP succeeded, the TCP mapping is removed again.
pub async fn open(mapper: &dyn PortMapper, local: SocketAddrV4) -> Result<OpenMapping, UpnpError> {
    let lease_secs = match add(mapper, Protocol::Tcp, local, LEASE_SECS).await {
        Ok(()) => LEASE_SECS,
        Err(UpnpError::OnlyPermanentLeases) => {
            tracing::info!("the box only accepts permanent UPnP leases; using lease 0");
            add(mapper, Protocol::Tcp, local, 0).await?;
            0
        }
        Err(e) => return Err(e),
    };
    if let Err(e) = add(mapper, Protocol::Udp, local, lease_secs).await {
        let _ = mapper.remove_mapping(Protocol::Tcp, local.port()).await;
        return Err(e);
    }
    Ok(OpenMapping { local, lease_secs })
}

/// Re-add both mappings, which extends their lease. Nothing to do for a
/// permanent lease.
pub async fn renew(mapper: &dyn PortMapper, mapping: &OpenMapping) -> Result<(), UpnpError> {
    if mapping.lease_secs == 0 {
        return Ok(());
    }
    for protocol in Protocol::BOTH {
        add(mapper, protocol, mapping.local, mapping.lease_secs).await?;
    }
    Ok(())
}

/// Remove both mappings. Both removals are attempted even if the first one
/// fails; the first error is returned. Each removal is bounded by
/// [`REMOVE_TIMEOUT`].
pub async fn close(mapper: &dyn PortMapper, mapping: &OpenMapping) -> Result<(), UpnpError> {
    let mut first_error = None;
    for protocol in Protocol::BOTH {
        let removal = mapper.remove_mapping(protocol, mapping.local.port());
        let result = match tokio::time::timeout(REMOVE_TIMEOUT, removal).await {
            Ok(result) => result,
            Err(_) => Err(UpnpError::Request("timed out".into())),
        };
        if let Err(e) = result {
            tracing::warn!("could not remove the {protocol:?} port mapping: {e}");
            if first_error.is_none() {
                first_error = Some(e);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

async fn add(
    mapper: &dyn PortMapper,
    protocol: Protocol,
    local: SocketAddrV4,
    lease_secs: u32,
) -> Result<(), UpnpError> {
    mapper
        .add_mapping(protocol, local, lease_secs, MAPPING_DESCRIPTION)
        .await
}

/// The real box, through `igd-next`.
#[derive(Debug, Default)]
pub struct IgdMapper {
    gateway: Mutex<Option<Gateway<Tokio>>>,
}

impl IgdMapper {
    /// A mapper that has not discovered anything yet.
    pub fn new() -> Self {
        Self::default()
    }

    fn gateway(&self) -> Result<Gateway<Tokio>, UpnpError> {
        self.gateway
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(UpnpError::NoGateway)
    }
}

fn igd_protocol(protocol: Protocol) -> PortMappingProtocol {
    match protocol {
        Protocol::Tcp => PortMappingProtocol::TCP,
        Protocol::Udp => PortMappingProtocol::UDP,
    }
}

fn map_add_error(e: AddPortError) -> UpnpError {
    match e {
        AddPortError::OnlyPermanentLeasesSupported => UpnpError::OnlyPermanentLeases,
        AddPortError::PortInUse => UpnpError::PortTaken,
        AddPortError::RequestError(r) => UpnpError::Request(r.to_string()),
        other => UpnpError::Refused(other.to_string()),
    }
}

impl PortMapper for IgdMapper {
    fn discover(&self) -> BoxFuture<'_, Result<Ipv4Addr, UpnpError>> {
        Box::pin(async move {
            // `SearchOptions` is non-exhaustive: start from the defaults.
            let mut options = SearchOptions::default();
            options.timeout = Some(DISCOVERY_TIMEOUT);
            options.single_search_timeout = Some(DISCOVERY_TIMEOUT);
            let gateway = igd_next::aio::tokio::search_gateway(options)
                .await
                .map_err(|e| {
                    tracing::info!("UPnP discovery failed: {e}");
                    UpnpError::NoGateway
                })?;
            let SocketAddr::V4(addr) = gateway.addr else {
                return Err(UpnpError::Request("IPv6 gateway not supported".into()));
            };
            *self.gateway.lock().unwrap_or_else(PoisonError::into_inner) = Some(gateway);
            Ok(*addr.ip())
        })
    }

    fn add_mapping<'a>(
        &'a self,
        protocol: Protocol,
        local: SocketAddrV4,
        lease_secs: u32,
        description: &'a str,
    ) -> BoxFuture<'a, Result<(), UpnpError>> {
        Box::pin(async move {
            self.gateway()?
                .add_port(
                    igd_protocol(protocol),
                    local.port(),
                    SocketAddr::V4(local),
                    lease_secs,
                    description,
                )
                .await
                .map_err(map_add_error)
        })
    }

    fn remove_mapping(
        &self,
        protocol: Protocol,
        external_port: u16,
    ) -> BoxFuture<'_, Result<(), UpnpError>> {
        Box::pin(async move {
            match self
                .gateway()?
                .remove_port(igd_protocol(protocol), external_port)
                .await
            {
                Ok(()) | Err(RemovePortError::NoSuchPortMapping) => Ok(()),
                Err(RemovePortError::ActionNotAuthorized) => {
                    Err(UpnpError::Refused("not authorized".into()))
                }
                Err(e) => Err(UpnpError::Request(e.to_string())),
            }
        })
    }

    fn mapping_entry(&self, index: u32) -> BoxFuture<'_, Result<Option<MappingEntry>, UpnpError>> {
        Box::pin(async move {
            match self.gateway()?.get_generic_port_mapping_entry(index).await {
                Ok(entry) => Ok(Some(MappingEntry {
                    protocol: match entry.protocol {
                        PortMappingProtocol::TCP => Protocol::Tcp,
                        PortMappingProtocol::UDP => Protocol::Udp,
                    },
                    external_port: entry.external_port,
                    internal_client: entry.internal_client,
                    description: entry.port_mapping_description,
                })),
                Err(GetGenericPortMappingEntryError::SpecifiedArrayIndexInvalid) => Ok(None),
                Err(GetGenericPortMappingEntryError::ActionNotAuthorized) => {
                    Err(UpnpError::Refused("not authorized".into()))
                }
                Err(e) => Err(UpnpError::Request(e.to_string())),
            }
        })
    }

    fn external_ip(&self) -> BoxFuture<'_, Result<IpAddr, UpnpError>> {
        Box::pin(async move {
            self.gateway()?
                .get_external_ip()
                .await
                .map_err(|e| UpnpError::Request(e.to_string()))
        })
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! An in-memory box for tests.

    use super::*;
    use std::sync::Arc;

    /// Scripted behaviour of the fake box.
    #[derive(Debug, Clone)]
    pub(crate) struct FakeBox {
        pub(crate) gateway: Option<Ipv4Addr>,
        pub(crate) external_ip: Result<IpAddr, UpnpError>,
        pub(crate) permanent_only: bool,
        pub(crate) refuse_udp: bool,
        pub(crate) refuse_all: Option<UpnpError>,
    }

    impl Default for FakeBox {
        fn default() -> Self {
            Self {
                gateway: Some(Ipv4Addr::new(192, 168, 1, 1)),
                external_ip: Ok(IpAddr::V4(Ipv4Addr::new(82, 64, 1, 2))),
                permanent_only: false,
                refuse_udp: false,
                refuse_all: None,
            }
        }
    }

    /// Records every action in `log` and keeps the mapping table.
    #[derive(Debug)]
    pub(crate) struct FakeMapper {
        pub(crate) script: FakeBox,
        pub(crate) table: Mutex<Vec<(MappingEntry, u32)>>,
        pub(crate) log: Arc<Mutex<Vec<String>>>,
    }

    impl FakeMapper {
        pub(crate) fn new(script: FakeBox, log: Arc<Mutex<Vec<String>>>) -> Self {
            Self {
                script,
                table: Mutex::new(Vec::new()),
                log,
            }
        }

        fn record(&self, event: String) {
            self.log.lock().unwrap().push(event);
        }

        pub(crate) fn mappings(&self) -> Vec<(MappingEntry, u32)> {
            self.table.lock().unwrap().clone()
        }
    }

    impl PortMapper for FakeMapper {
        fn discover(&self) -> BoxFuture<'_, Result<Ipv4Addr, UpnpError>> {
            self.record("upnp:discover".into());
            let gateway = self.script.gateway.ok_or(UpnpError::NoGateway);
            Box::pin(async move { gateway })
        }

        fn add_mapping<'a>(
            &'a self,
            protocol: Protocol,
            local: SocketAddrV4,
            lease_secs: u32,
            description: &'a str,
        ) -> BoxFuture<'a, Result<(), UpnpError>> {
            self.record(format!("upnp:add {protocol:?} lease={lease_secs}"));
            let result = if let Some(e) = &self.script.refuse_all {
                Err(e.clone())
            } else if self.script.permanent_only && lease_secs != 0 {
                Err(UpnpError::OnlyPermanentLeases)
            } else if self.script.refuse_udp && protocol == Protocol::Udp {
                Err(UpnpError::Refused("udp".into()))
            } else {
                let mut table = self.table.lock().unwrap();
                table.retain(|(e, _)| !(e.protocol == protocol && e.external_port == local.port()));
                table.push((
                    MappingEntry {
                        protocol,
                        external_port: local.port(),
                        internal_client: local.ip().to_string(),
                        description: description.to_owned(),
                    },
                    lease_secs,
                ));
                Ok(())
            };
            Box::pin(async move { result })
        }

        fn remove_mapping(
            &self,
            protocol: Protocol,
            external_port: u16,
        ) -> BoxFuture<'_, Result<(), UpnpError>> {
            self.record(format!("upnp:remove {protocol:?}"));
            self.table
                .lock()
                .unwrap()
                .retain(|(e, _)| !(e.protocol == protocol && e.external_port == external_port));
            Box::pin(async { Ok(()) })
        }

        fn mapping_entry(
            &self,
            index: u32,
        ) -> BoxFuture<'_, Result<Option<MappingEntry>, UpnpError>> {
            let entry = self
                .table
                .lock()
                .unwrap()
                .get(index as usize)
                .map(|(e, _)| e.clone());
            Box::pin(async move { Ok(entry) })
        }

        fn external_ip(&self) -> BoxFuture<'_, Result<IpAddr, UpnpError>> {
            self.record("upnp:external_ip".into());
            let ip = self.script.external_ip.clone();
            Box::pin(async move { ip })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{FakeBox, FakeMapper};
    use super::*;
    use std::sync::Arc;

    const LOCAL: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 20), 64738);

    fn mapper(script: FakeBox) -> (FakeMapper, Arc<Mutex<Vec<String>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        (FakeMapper::new(script, log.clone()), log)
    }

    #[tokio::test]
    async fn open_maps_tcp_and_udp_with_an_hour_lease() {
        let (m, log) = mapper(FakeBox::default());
        let mapping = open(&m, LOCAL).await.unwrap();
        assert_eq!(mapping.lease_secs, LEASE_SECS);
        assert_eq!(
            *log.lock().unwrap(),
            ["upnp:add Tcp lease=3600", "upnp:add Udp lease=3600"]
        );
        let table = m.mappings();
        assert_eq!(table.len(), 2);
        assert!(
            table
                .iter()
                .all(|(e, lease)| e.description == MAPPING_DESCRIPTION
                    && e.internal_client == "192.168.1.20"
                    && *lease == LEASE_SECS)
        );
    }

    #[tokio::test]
    async fn error_725_falls_back_to_a_permanent_lease() {
        let (m, log) = mapper(FakeBox {
            permanent_only: true,
            ..FakeBox::default()
        });
        let mapping = open(&m, LOCAL).await.unwrap();
        assert_eq!(mapping.lease_secs, 0);
        assert_eq!(
            *log.lock().unwrap(),
            [
                "upnp:add Tcp lease=3600",
                "upnp:add Tcp lease=0",
                "upnp:add Udp lease=0"
            ]
        );
        // Nothing to renew on a permanent lease.
        log.lock().unwrap().clear();
        renew(&m, &mapping).await.unwrap();
        assert!(log.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn udp_failure_removes_the_tcp_mapping() {
        let (m, _log) = mapper(FakeBox {
            refuse_udp: true,
            ..FakeBox::default()
        });
        assert_eq!(open(&m, LOCAL).await, Err(UpnpError::Refused("udp".into())));
        assert!(m.mappings().is_empty());
    }

    #[tokio::test]
    async fn refusal_is_reported() {
        let (m, _log) = mapper(FakeBox {
            refuse_all: Some(UpnpError::PortTaken),
            ..FakeBox::default()
        });
        assert_eq!(open(&m, LOCAL).await, Err(UpnpError::PortTaken));
    }

    #[tokio::test]
    async fn renew_re_adds_both() {
        let (m, log) = mapper(FakeBox::default());
        let mapping = open(&m, LOCAL).await.unwrap();
        log.lock().unwrap().clear();
        renew(&m, &mapping).await.unwrap();
        assert_eq!(
            *log.lock().unwrap(),
            ["upnp:add Tcp lease=3600", "upnp:add Udp lease=3600"]
        );
    }

    #[tokio::test]
    async fn close_removes_both() {
        let (m, log) = mapper(FakeBox::default());
        let mapping = open(&m, LOCAL).await.unwrap();
        log.lock().unwrap().clear();
        close(&m, &mapping).await.unwrap();
        assert_eq!(*log.lock().unwrap(), ["upnp:remove Tcp", "upnp:remove Udp"]);
        assert!(m.mappings().is_empty());
    }

    /// Real discovery on this machine's network: read-only (no mapping is
    /// made), it only checks that the answer, gateway or not, comes within
    /// the discovery timeout. Run with `-- --ignored`.
    #[tokio::test]
    #[ignore = "sends an SSDP discovery on the local network"]
    async fn real_discovery_is_bounded() {
        let started = std::time::Instant::now();
        let result = IgdMapper::new().discover().await;
        println!("discovery: {result:?} in {:?}", started.elapsed());
        assert!(started.elapsed() < DISCOVERY_TIMEOUT + Duration::from_secs(2));
    }

    #[tokio::test]
    async fn stale_removal_only_touches_our_own_leftovers() {
        let (m, _log) = mapper(FakeBox::default());
        {
            let mut table = m.table.lock().unwrap();
            let entry = |protocol, port, client: &str, description: &str| {
                (
                    MappingEntry {
                        protocol,
                        external_port: port,
                        internal_client: client.into(),
                        description: description.into(),
                    },
                    3600,
                )
            };
            table.push(entry(
                Protocol::Tcp,
                64738,
                "192.168.1.20",
                MAPPING_DESCRIPTION,
            ));
            table.push(entry(
                Protocol::Udp,
                64738,
                "192.168.1.20",
                MAPPING_DESCRIPTION,
            ));
            // Same description, another computer: not ours.
            table.push(entry(
                Protocol::Tcp,
                64739,
                "192.168.1.30",
                MAPPING_DESCRIPTION,
            ));
            // Ours, but another application's mapping.
            table.push(entry(Protocol::Tcp, 3074, "192.168.1.20", "Xbox"));
        }
        let removed = remove_stale(&m, *LOCAL.ip()).await;
        assert_eq!(removed, 2);
        let left: Vec<u16> = m.mappings().iter().map(|(e, _)| e.external_port).collect();
        assert_eq!(left, [64739, 3074]);
    }
}
