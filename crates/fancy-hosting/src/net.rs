//! Which addresses can host: classifying the box's public address, finding
//! this computer's LAN address and its Tailscale address.
//!
//! Both lookups use the same trick and need no extra dependency: a UDP socket
//! `connect()`ed to a target only asks the kernel for a route, it sends
//! nothing, and `local_addr()` then names the interface address that route
//! leaves from.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use serde::Serialize;

/// Tailscale's in-tailnet resolver: routed through the Tailscale interface
/// whenever Tailscale is up.
pub const TAILSCALE_PROBE: Ipv4Addr = Ipv4Addr::new(100, 100, 100, 100);

/// What an IPv4 address is good for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IpClass {
    /// Reachable from the Internet: can host.
    Public,
    /// RFC 1918 (`10/8`, `172.16/12`, `192.168/16`): behind another router.
    Private,
    /// Carrier-grade NAT, `100.64.0.0/10` (RFC 6598): an address shared with
    /// other subscribers (Free without a full-stack IP, 4G/5G boxes).
    Cgnat,
    /// Anything else that is not routable (loopback, link-local, unspecified,
    /// multicast, documentation, reserved, IPv6 from an IPv4-only query...).
    Other,
}

impl IpClass {
    /// Stable identifier for the UI.
    pub fn code(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Cgnat => "cgnat",
            Self::Other => "other",
        }
    }
}

/// Classify an IPv4 address.
pub fn classify(ip: Ipv4Addr) -> IpClass {
    let [a, b, c, _] = ip.octets();
    if ip.is_private() {
        IpClass::Private
    } else if is_cgnat(ip) {
        IpClass::Cgnat
    } else if ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        // 0/8 "this network", 192.0.0/24 protocol assignments,
        // 198.18/15 benchmarking, 240/4 reserved.
        || a == 0
        || (a, b, c) == (192, 0, 0)
        || (a == 198 && (b & 0xfe) == 18)
        || a >= 240
    {
        IpClass::Other
    } else {
        IpClass::Public
    }
}

/// Classify any address; IPv6 is [`IpClass::Other`] (the box's
/// `GetExternalIPAddress` answer is expected to be IPv4).
pub fn classify_ip(ip: IpAddr) -> IpClass {
    match ip {
        IpAddr::V4(v4) => classify(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpClass::Other, classify),
    }
}

/// Whether `ip` is in `100.64.0.0/10`.
pub fn is_cgnat(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (b & 0xc0) == 64
}

/// The local IPv4 address the route to `target` leaves from. Sends nothing.
pub fn local_ip_toward(target: Ipv4Addr) -> io::Result<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    // Port 9 (discard): any port works, nothing is sent.
    socket.connect((target, 9))?;
    match socket.local_addr()? {
        SocketAddr::V4(v4) if !v4.ip().is_unspecified() => Ok(*v4.ip()),
        _ => Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            "no IPv4 route to the target",
        )),
    }
}

/// Decide whether the address used toward [`TAILSCALE_PROBE`] is a Tailscale
/// address. It is when it is in `100.64/10` *and* differs from the address
/// used toward the gateway: a computer whose own LAN address is a CGNAT one
/// (a 4G USB modem, say) would otherwise be mistaken for a Tailscale node.
pub fn tailscale_candidate(
    toward_tailscale: Option<Ipv4Addr>,
    toward_gateway: Option<Ipv4Addr>,
) -> Option<Ipv4Addr> {
    toward_tailscale.filter(|ip| is_cgnat(*ip) && Some(*ip) != toward_gateway)
}

/// This computer's Tailscale address, if Tailscale is up.
///
/// Heuristic, see [`tailscale_candidate`]: no interface name is read (that
/// would need a new dependency), so another VPN that routes `100.100.100.100`
/// through a `100.64/10` address would be taken for Tailscale.
pub fn tailscale_ip(gateway: Ipv4Addr) -> Option<Ipv4Addr> {
    tailscale_candidate(
        local_ip_toward(TAILSCALE_PROBE).ok(),
        local_ip_toward(gateway).ok(),
    )
}

/// Network lookups, behind a trait so the session can be tested offline.
pub trait NetProbe: Send + Sync + std::fmt::Debug {
    /// See [`local_ip_toward`].
    fn local_ip_toward(&self, target: Ipv4Addr) -> io::Result<Ipv4Addr>;
    /// See [`tailscale_ip`].
    fn tailscale_ip(&self, gateway: Ipv4Addr) -> Option<Ipv4Addr>;
}

/// The real network.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemNet;

impl NetProbe for SystemNet {
    fn local_ip_toward(&self, target: Ipv4Addr) -> io::Result<Ipv4Addr> {
        local_ip_toward(target)
    }

    fn tailscale_ip(&self, gateway: Ipv4Addr) -> Option<Ipv4Addr> {
        tailscale_ip(gateway)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    #[test]
    fn classification_table() {
        let cases = [
            ("82.64.1.2", IpClass::Public),
            ("8.8.8.8", IpClass::Public),
            ("100.63.255.255", IpClass::Public),
            ("100.128.0.0", IpClass::Public),
            ("172.15.0.1", IpClass::Public),
            ("172.32.0.1", IpClass::Public),
            ("10.0.0.1", IpClass::Private),
            ("172.16.0.1", IpClass::Private),
            ("172.31.255.255", IpClass::Private),
            ("192.168.1.1", IpClass::Private),
            ("100.64.0.0", IpClass::Cgnat),
            ("100.100.100.100", IpClass::Cgnat),
            ("100.127.255.255", IpClass::Cgnat),
            ("127.0.0.1", IpClass::Other),
            ("169.254.1.1", IpClass::Other),
            ("0.0.0.0", IpClass::Other),
            ("0.1.2.3", IpClass::Other),
            ("255.255.255.255", IpClass::Other),
            ("224.0.0.1", IpClass::Other),
            ("192.0.2.1", IpClass::Other),
            ("192.0.0.8", IpClass::Other),
            ("198.18.0.1", IpClass::Other),
            ("198.19.255.1", IpClass::Other),
            ("198.20.0.1", IpClass::Public),
            ("240.0.0.1", IpClass::Other),
        ];
        for (ip, class) in cases {
            assert_eq!(classify(v4(ip)), class, "{ip}");
        }
    }

    #[test]
    fn classify_ip_handles_v6() {
        assert_eq!(classify_ip("2001:db8::1".parse().unwrap()), IpClass::Other);
        assert_eq!(
            classify_ip("::ffff:82.64.1.2".parse().unwrap()),
            IpClass::Public
        );
        assert_eq!(
            classify_ip("::ffff:100.64.1.2".parse().unwrap()),
            IpClass::Cgnat
        );
    }

    #[test]
    fn tailscale_detection() {
        let ts = Some(v4("100.101.102.103"));
        let lan = Some(v4("192.168.1.20"));
        assert_eq!(tailscale_candidate(ts, lan), ts);
        // No Tailscale: the default route answers with the LAN address.
        assert_eq!(tailscale_candidate(lan, lan), None);
        // CGNAT address on the LAN itself (4G modem): not Tailscale.
        let cgnat_lan = Some(v4("100.70.1.2"));
        assert_eq!(tailscale_candidate(cgnat_lan, cgnat_lan), None);
        assert_eq!(tailscale_candidate(None, lan), None);
        assert_eq!(tailscale_candidate(ts, None), ts);
    }

    #[test]
    fn loopback_route_is_loopback() {
        assert_eq!(
            local_ip_toward(Ipv4Addr::LOCALHOST).unwrap(),
            Ipv4Addr::LOCALHOST
        );
    }
}
