//! The one error type a hosting attempt can end with.

use std::net::IpAddr;

use serde::ser::SerializeStruct;

use crate::duckdns::DuckDnsError;
use crate::group::GroupError;
use crate::net::IpClass;
use crate::upnp::UpnpError;

/// Why hosting could not start or stop. [`HostingError::code`] is stable and
/// meant for the UI to translate; the `Display` text is English, for logs,
/// and never contains a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HostingError {
    /// The group has no server password: hosting is refused.
    #[error("the group has no server password")]
    PasswordMissing,
    /// `groupe.json` is invalid.
    #[error("invalid group configuration: {0}")]
    InvalidConfig(GroupError),
    /// No `mumble-server` executable was found.
    #[error("mumble-server was not found")]
    ServerNotFound,
    /// Something on this computer already listens on the Mumble port.
    #[error("port {0} is already in use on this computer")]
    PortInUse(u16),
    /// The server process could not be started, or never started listening.
    #[error("mumble-server could not start: {0}")]
    ServerStartFailed(String),
    /// The server process exited while starting.
    #[error("mumble-server exited while starting (exit code {0:?})")]
    ServerExited(Option<i32>),
    /// A file could not be written.
    #[error("file error: {0}")]
    Io(String),
    /// No UPnP gateway answered: UPnP is off on the box.
    #[error("no UPnP gateway answered")]
    UpnpUnavailable,
    /// The box refused to open the port.
    #[error("the box refused to open the port: {0}")]
    UpnpRefused(String),
    /// The box already forwards the port to another computer.
    #[error("the box already forwards the port to another computer")]
    UpnpPortTaken,
    /// This computer's LAN address could not be determined.
    #[error("could not determine the local address")]
    LocalIpUnknown,
    /// The box did not report its public address.
    #[error("the box did not report its public address: {0}")]
    ExternalIpUnknown(String),
    /// The box's address is shared (CGNAT) or private, and no Tailscale
    /// address is available as a fallback.
    #[error("the connection cannot host: shared or private address {external_ip} ({class:?})")]
    SharedIp {
        /// What the box reported.
        external_ip: IpAddr,
        /// Why it cannot host.
        class: IpClass,
    },
    /// DuckDNS refused or could not be reached.
    #[error("DuckDNS update failed: {0}")]
    DuckDnsFailed(DuckDnsError),
    /// Stopping left something behind (a port mapping, a process).
    #[error("stopping did not complete: {0}")]
    StopIncomplete(String),
}

impl HostingError {
    /// Stable identifier for the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::PasswordMissing => "password_missing",
            Self::InvalidConfig(_) => "config_invalid",
            Self::ServerNotFound => "server_not_found",
            Self::PortInUse(_) => "port_in_use",
            Self::ServerStartFailed(_) => "server_start_failed",
            Self::ServerExited(_) => "server_exited",
            Self::Io(_) => "io_error",
            Self::UpnpUnavailable => "upnp_unavailable",
            Self::UpnpRefused(_) => "upnp_refused",
            Self::UpnpPortTaken => "upnp_port_taken",
            Self::LocalIpUnknown => "local_ip_unknown",
            Self::ExternalIpUnknown(_) => "external_ip_unknown",
            Self::SharedIp { .. } => "shared_ip",
            Self::DuckDnsFailed(DuckDnsError::Rejected) => "duckdns_rejected",
            Self::DuckDnsFailed(_) => "duckdns_failed",
            Self::StopIncomplete(_) => "stop_incomplete",
        }
    }

    /// The more precise code underneath, when there is one: the field that
    /// makes a group file invalid, or the kind of address behind a
    /// `shared_ip` (`cgnat`, `private`: a router behind the box, `other`).
    pub fn detail_code(&self) -> Option<&'static str> {
        match self {
            Self::InvalidConfig(e) => Some(e.code()),
            Self::SharedIp { class, .. } => Some(class.code()),
            _ => None,
        }
    }
}

impl From<GroupError> for HostingError {
    fn from(e: GroupError) -> Self {
        match e {
            GroupError::PasswordMissing => Self::PasswordMissing,
            other => Self::InvalidConfig(other),
        }
    }
}

impl From<UpnpError> for HostingError {
    fn from(e: UpnpError) -> Self {
        match e {
            UpnpError::NoGateway => Self::UpnpUnavailable,
            UpnpError::PortTaken => Self::UpnpPortTaken,
            other => Self::UpnpRefused(other.to_string()),
        }
    }
}

/// `{ "code": ..., "detailCode": ..., "message": ... }` for a UI.
impl serde::Serialize for HostingError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("HostingError", 3)?;
        s.serialize_field("code", self.code())?;
        s.serialize_field("detailCode", &self.detail_code())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        let cases = [
            (HostingError::PasswordMissing, "password_missing"),
            (HostingError::ServerNotFound, "server_not_found"),
            (HostingError::UpnpRefused("x".into()), "upnp_refused"),
            (
                HostingError::SharedIp {
                    external_ip: "100.64.1.1".parse().unwrap(),
                    class: IpClass::Cgnat,
                },
                "shared_ip",
            ),
            (
                HostingError::DuckDnsFailed(DuckDnsError::Network("x".into())),
                "duckdns_failed",
            ),
            (
                HostingError::DuckDnsFailed(DuckDnsError::Rejected),
                "duckdns_rejected",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
        }
    }

    #[test]
    fn group_and_upnp_errors_convert() {
        assert_eq!(
            HostingError::from(GroupError::PasswordMissing),
            HostingError::PasswordMissing
        );
        let shared = HostingError::SharedIp {
            external_ip: "100.64.1.1".parse().unwrap(),
            class: IpClass::Cgnat,
        };
        assert_eq!(shared.detail_code(), Some("cgnat"));
        let invalid = HostingError::from(GroupError::KeyInvalid);
        assert_eq!(invalid.code(), "config_invalid");
        assert_eq!(invalid.detail_code(), Some("key_invalid"));
        assert_eq!(
            HostingError::from(UpnpError::NoGateway),
            HostingError::UpnpUnavailable
        );
        assert_eq!(
            HostingError::from(UpnpError::PortTaken),
            HostingError::UpnpPortTaken
        );
        assert_eq!(
            HostingError::from(UpnpError::OnlyPermanentLeases).code(),
            "upnp_refused"
        );
    }

    #[test]
    fn serialises_for_the_ui() {
        let value = serde_json::to_value(HostingError::from(GroupError::KeyInvalid)).unwrap();
        assert_eq!(value["code"], "config_invalid");
        assert_eq!(value["detailCode"], "key_invalid");
        assert!(value["message"].as_str().unwrap().contains("private key"));
    }
}
