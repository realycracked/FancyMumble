//! "Whoever launches the app hosts": everything a client needs to host the
//! group's Mumble server itself, for as long as it is running.
//!
//! The design is `docs/HEBERGEMENT-AUTOMATIQUE.md`. In short: the group shares
//! one `groupe.json` ([`group`]) holding a DuckDNS name, a mandatory server
//! password, one server certificate for every host and the ordered list of
//! hosts. Whoever hosts runs the official `mumble-server` as a child process
//! ([`server`], [`ini`]), opens port 64738 on the box by UPnP ([`upnp`]),
//! checks the box is not behind a shared address ([`net`]), and points the
//! DuckDNS name at itself ([`duckdns`]). [`session::HostingSession`] runs
//! those steps in order and undoes them on stop. [`election`] holds the pure
//! rules that decide who hosts.
//!
//! This crate does not depend on any particular client: no `mumble-tauri`, no
//! `mumble-protocol`. Errors carry stable string codes ([`HostingError::code`])
//! for the UI to translate.

pub mod duckdns;
pub mod election;
mod error;
mod fsutil;
pub mod group;
pub mod ini;
pub mod net;
pub mod server;
pub mod session;
pub mod upnp;

pub use error::HostingError;
pub use group::{GroupConfig, GroupError, HostEntry};
pub use session::{Backends, HostingPaths, HostingSession, Mode};

/// The Mumble port, opened on the box and listened on by the server.
pub const MUMBLE_PORT: u16 = 64738;

/// A boxed, sendable future: keeps the platform traits ([`upnp::PortMapper`],
/// [`duckdns::DnsUpdater`]) object-safe so tests can swap in fakes.
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;
