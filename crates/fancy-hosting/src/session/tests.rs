//! Session ordering and cleanup, against a fake box, server, DuckDNS and
//! network.

use std::io;
use std::net::Ipv4Addr;
use std::sync::Mutex;

use super::*;
use crate::BoxFuture;
use crate::duckdns::DuckDnsError;
use crate::group::HostEntry;
use crate::upnp::fake::{FakeBox, FakeMapper};
use crate::upnp::{MAPPING_DESCRIPTION, MappingEntry, Protocol, UpnpError};

type Log = Arc<Mutex<Vec<String>>>;

const LAN_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);
const TAILSCALE_IP: Ipv4Addr = Ipv4Addr::new(100, 101, 102, 103);

#[derive(Debug)]
struct FakeLauncher {
    log: Log,
    fail: Option<HostingError>,
}

impl ServerLauncher for FakeLauncher {
    fn launch(&self, spec: &LaunchSpec) -> Result<Box<dyn ServerProcess>, HostingError> {
        assert!(spec.ini_path.is_file(), "ini written before the launch");
        self.log.lock().unwrap().push("server:launch".into());
        match &self.fail {
            Some(e) => Err(e.clone()),
            None => Ok(Box::new(FakeProcess {
                log: self.log.clone(),
                running: true,
            })),
        }
    }
}

#[derive(Debug)]
struct FakeProcess {
    log: Log,
    running: bool,
}

impl ServerProcess for FakeProcess {
    fn is_running(&mut self) -> bool {
        self.running
    }

    fn stop(&mut self) -> io::Result<()> {
        self.running = false;
        self.log.lock().unwrap().push("server:stop".into());
        Ok(())
    }
}

impl Drop for FakeProcess {
    fn drop(&mut self) {
        if self.running {
            self.log.lock().unwrap().push("server:killed".into());
        }
    }
}

#[derive(Debug)]
struct FakeDns {
    log: Log,
    result: Result<(), DuckDnsError>,
}

impl DnsUpdater for FakeDns {
    fn update<'a>(
        &'a self,
        domain: &'a str,
        token: &'a str,
        ip: Option<IpAddr>,
    ) -> BoxFuture<'a, Result<(), DuckDnsError>> {
        assert_eq!(domain, "exemple");
        assert_eq!(token, "00000000-0000-0000-0000-000000000000");
        let ip = ip.map_or_else(|| "auto".to_owned(), |ip| ip.to_string());
        self.log.lock().unwrap().push(format!("dns:update {ip}"));
        let result = self.result.clone();
        Box::pin(async move { result })
    }
}

#[derive(Debug)]
struct FakeNet {
    tailscale: Option<Ipv4Addr>,
}

impl NetProbe for FakeNet {
    fn local_ip_toward(&self, _target: Ipv4Addr) -> io::Result<Ipv4Addr> {
        Ok(LAN_IP)
    }

    fn tailscale_ip(&self, _gateway: Ipv4Addr) -> Option<Ipv4Addr> {
        self.tailscale
    }
}

/// Everything a test can script.
struct World {
    script: FakeBox,
    launch_failure: Option<HostingError>,
    dns_result: Result<(), DuckDnsError>,
    tailscale: Option<Ipv4Addr>,
}

impl Default for World {
    fn default() -> Self {
        Self {
            script: FakeBox::default(),
            launch_failure: None,
            dns_result: Ok(()),
            tailscale: None,
        }
    }
}

struct Harness {
    log: Log,
    mapper: Arc<FakeMapper>,
    backends: Backends,
    dir: tempfile::TempDir,
}

impl Harness {
    fn new(world: World) -> Self {
        let log: Log = Arc::default();
        let mapper = Arc::new(FakeMapper::new(world.script, log.clone()));
        let backends = Backends {
            mapper: mapper.clone(),
            launcher: Arc::new(FakeLauncher {
                log: log.clone(),
                fail: world.launch_failure,
            }),
            dns: Arc::new(FakeDns {
                log: log.clone(),
                result: world.dns_result,
            }),
            net: Arc::new(FakeNet {
                tailscale: world.tailscale,
            }),
        };
        Self {
            log,
            mapper,
            backends,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn paths(&self) -> HostingPaths {
        HostingPaths::new(self.dir.path().join("hebergement"))
    }

    async fn start(&self, config: &GroupConfig) -> Result<HostingSession, HostingError> {
        HostingSession::start_with(config, &self.paths(), self.backends.clone()).await
    }

    fn events(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn clear(&self) {
        self.log.lock().unwrap().clear();
    }
}

fn config() -> GroupConfig {
    GroupConfig::create(
        "Les potes",
        "exemple",
        "00000000-0000-0000-0000-000000000000",
        vec![HostEntry {
            name: "Alice".into(),
            cert_sha256: "a".repeat(64),
        }],
    )
    .unwrap()
}

const OPENED: [&str; 4] = [
    "server:launch",
    "upnp:discover",
    "upnp:add Tcp lease=3600",
    "upnp:add Udp lease=3600",
];
const CLOSED: [&str; 3] = ["upnp:remove Tcp", "upnp:remove Udp", "server:stop"];

fn seq(parts: &[&[&str]]) -> Vec<String> {
    parts
        .iter()
        .flat_map(|p| p.iter())
        .map(|s| (*s).to_owned())
        .collect()
}

#[tokio::test]
async fn internet_mode_runs_every_step_in_order() {
    let h = Harness::new(World::default());
    let mut session = h.start(&config()).await.unwrap();
    assert_eq!(
        h.events(),
        seq(&[&OPENED, &["upnp:external_ip", "dns:update 82.64.1.2"]])
    );
    assert_eq!(session.mode(), Mode::Internet);
    assert_eq!(session.published_ip(), Some("82.64.1.2".parse().unwrap()));
    assert_eq!(session.hostname(), "exemple.duckdns.org");
    assert!(session.has_port_mapping());
    assert!(session.is_server_running());
    assert!(session.renewal.is_some(), "a timed lease is renewed");
    assert_eq!(h.mapper.mappings().len(), 2);

    h.clear();
    session.stop().await.unwrap();
    assert_eq!(
        h.events(),
        seq(&[&CLOSED]),
        "mapping removed before the server stops"
    );
    assert!(h.mapper.mappings().is_empty());
}

#[tokio::test]
async fn server_files_are_written_privately_with_relative_names() {
    let h = Harness::new(World::default());
    let config = config();
    let session = h.start(&config).await.unwrap();
    let paths = h.paths();
    let ini = std::fs::read_to_string(paths.ini()).unwrap();
    assert!(ini.contains(&format!("serverpassword=\"{}\"", config.server_password)));
    assert!(ini.contains("sslCert=\"server-cert.pem\""));
    assert!(ini.contains("database=\"mumble-server.sqlite\""));
    assert!(ini.contains("users=10"));
    assert_eq!(
        std::fs::read_to_string(paths.key()).unwrap(),
        config.server_key_pem
    );
    assert_eq!(
        std::fs::read_to_string(paths.cert()).unwrap(),
        config.server_cert_pem
    );
    #[cfg(unix)]
    for file in [paths.ini(), paths.key(), paths.cert()] {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", file.display());
    }
    session.stop().await.unwrap();
}

#[tokio::test]
async fn empty_password_is_refused_before_anything_happens() {
    let h = Harness::new(World::default());
    let mut config = config();
    config.server_password.clear();
    let err = h.start(&config).await.unwrap_err();
    assert_eq!(err, HostingError::PasswordMissing);
    assert_eq!(err.code(), "password_missing");
    assert!(h.events().is_empty());
    assert!(!h.paths().ini().exists(), "nothing written");
}

#[tokio::test]
async fn invalid_group_is_refused_before_anything_happens() {
    let h = Harness::new(World::default());
    let mut config = config();
    config.duckdns_domain = "pas valide".into();
    let err = h.start(&config).await.unwrap_err();
    assert_eq!(err.code(), "config_invalid");
    assert_eq!(err.detail_code(), Some("duckdns_domain_invalid"));
    assert!(h.events().is_empty());
}

#[tokio::test]
async fn server_failure_stops_before_the_box() {
    let h = Harness::new(World {
        launch_failure: Some(HostingError::PortInUse(MUMBLE_PORT)),
        ..World::default()
    });
    let err = h.start(&config()).await.unwrap_err();
    assert_eq!(err.code(), "port_in_use");
    assert_eq!(h.events(), ["server:launch"]);
}

#[tokio::test]
async fn no_upnp_gateway_keeps_hosting_with_a_hand_forwarded_port() {
    let h = Harness::new(World {
        script: FakeBox {
            gateway: None,
            ..FakeBox::default()
        },
        ..World::default()
    });
    let mut session = h.start(&config()).await.unwrap();
    assert_eq!(session.mode(), Mode::ManualPort);
    assert!(!session.has_port_mapping());
    assert!(session.is_server_running());
    assert_eq!(session.published_ip(), None);
    // DuckDNS takes the address it sees: the box cannot tell us ours.
    assert_eq!(
        h.events(),
        ["server:launch", "upnp:discover", "dns:update auto"]
    );
    h.clear();
    session.stop().await.unwrap();
    // Nothing to close on the box, only the server to stop.
    assert_eq!(h.events(), ["server:stop"]);
}

#[tokio::test]
async fn refused_mapping_keeps_hosting_with_a_hand_forwarded_port() {
    let h = Harness::new(World {
        script: FakeBox {
            refuse_all: Some(UpnpError::Refused("606".into())),
            ..FakeBox::default()
        },
        ..World::default()
    });
    let mut session = h.start(&config()).await.unwrap();
    assert_eq!(session.mode(), Mode::ManualPort);
    assert!(!session.has_port_mapping());
    assert!(session.is_server_running());
    let events = h.events();
    assert_eq!(events.first().map(String::as_str), Some("server:launch"));
    assert_eq!(events.last().map(String::as_str), Some("dns:update auto"));
    assert!(!events.iter().any(|e| e == "server:stop"));
}

#[tokio::test]
async fn hand_forwarded_port_still_needs_duckdns() {
    let h = Harness::new(World {
        script: FakeBox {
            gateway: None,
            ..FakeBox::default()
        },
        dns_result: Err(DuckDnsError::Rejected),
        ..World::default()
    });
    let err = h.start(&config()).await.unwrap_err();
    assert_eq!(err.code(), "duckdns_rejected");
    assert_eq!(
        h.events(),
        [
            "server:launch",
            "upnp:discover",
            "dns:update auto",
            "server:stop"
        ]
    );
}

#[tokio::test]
async fn port_taken_by_another_computer_is_its_own_error() {
    let h = Harness::new(World {
        script: FakeBox {
            refuse_all: Some(UpnpError::PortTaken),
            ..FakeBox::default()
        },
        ..World::default()
    });
    let err = h.start(&config()).await.unwrap_err();
    assert_eq!(err.code(), "upnp_port_taken");
}

#[tokio::test]
async fn permanent_lease_box_needs_no_renewal() {
    let h = Harness::new(World {
        script: FakeBox {
            permanent_only: true,
            ..FakeBox::default()
        },
        ..World::default()
    });
    let session = h.start(&config()).await.unwrap();
    assert!(session.renewal.is_none());
    assert!(h.mapper.mappings().iter().all(|(_, lease)| *lease == 0));
    session.stop().await.unwrap();
    assert!(h.mapper.mappings().is_empty());
}

#[tokio::test]
async fn shared_address_without_tailscale_fails_and_cleans_up() {
    let h = Harness::new(World {
        script: FakeBox {
            external_ip: Ok("100.70.1.2".parse().unwrap()),
            ..FakeBox::default()
        },
        ..World::default()
    });
    let err = h.start(&config()).await.unwrap_err();
    assert_eq!(err.code(), "shared_ip");
    assert_eq!(
        err,
        HostingError::SharedIp {
            external_ip: "100.70.1.2".parse().unwrap(),
            class: IpClass::Cgnat,
        }
    );
    assert_eq!(h.events(), seq(&[&OPENED, &["upnp:external_ip"], &CLOSED]));
    assert!(h.mapper.mappings().is_empty());
}

#[tokio::test]
async fn private_box_address_is_also_refused() {
    let h = Harness::new(World {
        script: FakeBox {
            external_ip: Ok("10.0.0.2".parse().unwrap()),
            ..FakeBox::default()
        },
        ..World::default()
    });
    let err = h.start(&config()).await.unwrap_err();
    assert!(matches!(
        err,
        HostingError::SharedIp {
            class: IpClass::Private,
            ..
        }
    ));
}

#[tokio::test]
async fn shared_address_with_tailscale_publishes_the_tailscale_address() {
    let h = Harness::new(World {
        script: FakeBox {
            external_ip: Ok("100.70.1.2".parse().unwrap()),
            ..FakeBox::default()
        },
        tailscale: Some(TAILSCALE_IP),
        ..World::default()
    });
    let session = h.start(&config()).await.unwrap();
    assert_eq!(session.mode(), Mode::Tailscale);
    assert_eq!(session.published_ip(), Some(IpAddr::V4(TAILSCALE_IP)));
    assert!(!session.has_port_mapping(), "useless mapping closed");
    assert!(session.renewal.is_none());
    assert_eq!(
        h.events(),
        seq(&[
            &OPENED,
            &[
                "upnp:external_ip",
                "upnp:remove Tcp",
                "upnp:remove Udp",
                "dns:update 100.101.102.103"
            ]
        ])
    );
    h.clear();
    session.stop().await.unwrap();
    assert_eq!(h.events(), ["server:stop"]);
}

#[tokio::test]
async fn duckdns_failure_cleans_up_in_order() {
    let h = Harness::new(World {
        dns_result: Err(DuckDnsError::Rejected),
        ..World::default()
    });
    let err = h.start(&config()).await.unwrap_err();
    assert_eq!(err.code(), "duckdns_rejected");
    assert_eq!(
        h.events(),
        seq(&[
            &OPENED,
            &["upnp:external_ip", "dns:update 82.64.1.2"],
            &CLOSED
        ])
    );
}

#[tokio::test]
async fn unknown_external_address_cleans_up() {
    let h = Harness::new(World {
        script: FakeBox {
            external_ip: Err(UpnpError::Request("501".into())),
            ..FakeBox::default()
        },
        ..World::default()
    });
    let err = h.start(&config()).await.unwrap_err();
    assert_eq!(err.code(), "external_ip_unknown");
    assert_eq!(h.events(), seq(&[&OPENED, &["upnp:external_ip"], &CLOSED]));
}

#[tokio::test]
async fn leftovers_from_a_crash_are_removed_before_mapping() {
    let h = Harness::new(World::default());
    {
        let mut table = h.mapper.table.lock().unwrap();
        for protocol in Protocol::BOTH {
            table.push((
                MappingEntry {
                    protocol,
                    external_port: 50000,
                    internal_client: LAN_IP.to_string(),
                    description: MAPPING_DESCRIPTION.into(),
                },
                3600,
            ));
        }
    }
    let session = h.start(&config()).await.unwrap();
    let events = h.events();
    assert_eq!(
        &events[..4],
        [
            "server:launch",
            "upnp:discover",
            "upnp:remove Tcp",
            "upnp:remove Udp"
        ]
    );
    let ports: Vec<u16> = h
        .mapper
        .mappings()
        .iter()
        .map(|(e, _)| e.external_port)
        .collect();
    assert_eq!(ports, [MUMBLE_PORT, MUMBLE_PORT]);
    session.stop().await.unwrap();
}

#[test]
fn stop_blocking_works_outside_any_runtime() {
    let h = Harness::new(World::default());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let session = runtime.block_on(h.start(&config())).unwrap();
    // The application's runtime may already be gone at exit.
    drop(runtime);
    h.clear();
    session.stop_blocking(Duration::from_secs(5)).unwrap();
    assert_eq!(h.events(), seq(&[&CLOSED]));
}

#[tokio::test]
async fn dropping_a_session_kills_the_server() {
    let h = Harness::new(World::default());
    let session = h.start(&config()).await.unwrap();
    h.clear();
    drop(session);
    assert_eq!(h.events(), ["server:killed"]);
}

/// The real `mumble-server` of this machine, with a fake box and DuckDNS:
/// starts, listens, serves the group's certificate, stops. Needs the server
/// installed, port 64738 free and the `openssl` command; run with
/// `cargo test -p fancy-hosting -- --ignored` as a regular user (as root,
/// mumble-server switches to its own system account, which cannot read the
/// 0600 key).
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs mumble-server, openssl and a free port 64738"]
async fn real_mumble_server_serves_the_group_certificate() {
    let exe = server::locate_server(None).expect("mumble-server installed");
    let mut h = Harness::new(World::default());
    h.backends.launcher = Arc::new(MumbleServerLauncher::new(exe));
    let config = config();
    let mut session = h.start(&config).await.unwrap();
    assert!(session.is_server_running());

    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(
            "openssl s_client -connect 127.0.0.1:64738 </dev/null 2>/dev/null \
             | openssl x509 -noout -fingerprint -sha256",
        )
        .output()
        .unwrap();
    let served = String::from_utf8_lossy(&output.stdout)
        .rsplit('=')
        .next()
        .unwrap()
        .trim()
        .replace(':', "")
        .to_ascii_lowercase();
    assert_eq!(served, config.server_cert_sha256().unwrap());

    session.stop().await.unwrap();
    assert!(!server::port_accepts(MUMBLE_PORT), "server gone after stop");
    let log = std::fs::read_to_string(h.paths().output_log()).unwrap_or_default();
    println!("--- mumble-server output ---\n{log}");
}
