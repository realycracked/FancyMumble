//! The election's wiring, with a fake world: what is probed, how long backups
//! wait, when hosting starts, and which connection the page is asked for.

#![allow(clippy::unwrap_used, reason = "unwrap is acceptable in test code")]

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

const HOST: &str = "exemple.duckdns.org";

/// A scripted world. Probes answer from `probes` in order (then `false`),
/// sleeps return at once unless `sleep_forever`, and everything is recorded.
struct Fake {
    setup: Setup,
    probes: StdMutex<VecDeque<bool>>,
    hosting: Option<Mode>,
    start_fails: bool,
    jitter: u64,
    sleep_forever: bool,
    probed: AtomicUsize,
    started: AtomicUsize,
    slept: StdMutex<Vec<Duration>>,
    statuses: StdMutex<Vec<ElectionStatus>>,
    requests: StdMutex<Vec<ConnectRequest>>,
}

impl Fake {
    fn new(setup: Setup, probes: &[bool]) -> Self {
        Self {
            setup,
            probes: StdMutex::new(probes.iter().copied().collect()),
            hosting: None,
            start_fails: false,
            jitter: 0,
            sleep_forever: false,
            probed: AtomicUsize::new(0),
            started: AtomicUsize::new(0),
            slept: StdMutex::new(Vec::new()),
            statuses: StdMutex::new(Vec::new()),
            requests: StdMutex::new(Vec::new()),
        }
    }

    fn phases(&self) -> Vec<Phase> {
        self.statuses
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.phase)
            .collect()
    }

    fn requests(&self) -> Vec<ConnectRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn slept(&self) -> Vec<Duration> {
        self.slept.lock().unwrap().clone()
    }
}

impl Env for Fake {
    async fn setup(&self) -> Setup {
        self.setup.clone()
    }

    async fn probe(&self, host: &str) -> bool {
        assert_eq!(host, HOST);
        let _count = self.probed.fetch_add(1, Ordering::SeqCst);
        self.probes.lock().unwrap().pop_front().unwrap_or(false)
    }

    async fn sleep(&self, duration: Duration) {
        self.slept.lock().unwrap().push(duration);
        if self.sleep_forever {
            std::future::pending::<()>().await;
        }
    }

    async fn hosting_mode(&self) -> Option<Mode> {
        self.hosting
    }

    async fn start_hosting(&self) -> Result<Mode, CommandError> {
        let _count = self.started.fetch_add(1, Ordering::SeqCst);
        if self.start_fails {
            Err(CommandError::new("server_not_found", "test"))
        } else {
            Ok(Mode::Internet)
        }
    }

    fn jitter_ms(&self) -> u64 {
        self.jitter
    }

    fn publish(&self, status: ElectionStatus) {
        self.statuses.lock().unwrap().push(status);
    }

    fn request_connect(&self, request: ConnectRequest) {
        self.requests.lock().unwrap().push(request);
    }
}

fn ready(rank: Option<usize>, auto_host: bool) -> Setup {
    Setup::Ready(Params {
        hostname: HOST.into(),
        rank,
        auto_host,
        login: GroupLogin {
            username: "Zoé".into(),
            cert_label: Some("default".into()),
        },
    })
}

fn local_request() -> ConnectRequest {
    ConnectRequest {
        host: LOCAL_HOST.into(),
        port: MUMBLE_PORT,
        group_host: HOST.into(),
        local: true,
        username: "Zoé".into(),
        cert_label: Some("default".into()),
    }
}

fn group_request() -> ConnectRequest {
    ConnectRequest {
        host: HOST.into(),
        local: false,
        ..local_request()
    }
}

async fn run_fake(fake: &Fake) -> Ended {
    run(fake, &CancellationToken::new()).await
}

#[tokio::test]
async fn without_a_group_nothing_happens() {
    let fake = Fake::new(Setup::NoGroup, &[]);
    assert_eq!(run_fake(&fake).await, Ended::NoGroup);
    assert_eq!(fake.phases(), [Phase::NoGroup]);
    assert_eq!(fake.probed.load(Ordering::SeqCst), 0);
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn without_a_login_the_screen_asks_for_one() {
    let fake = Fake::new(Setup::NeedsJoin { rank: Some(1) }, &[]);
    assert_eq!(run_fake(&fake).await, Ended::NeedsJoin);
    let statuses = fake.statuses.lock().unwrap().clone();
    assert_eq!(statuses.len(), 1);
    assert_eq!(statuses[0].phase, Phase::NeedsJoin);
    assert_eq!(statuses[0].rank, Some(1));
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn a_server_that_answers_is_joined_whoever_we_are() {
    for rank in [Some(0), Some(2), None] {
        let fake = Fake::new(ready(rank, true), &[true]);
        assert_eq!(run_fake(&fake).await, Ended::Connecting);
        assert_eq!(fake.started.load(Ordering::SeqCst), 0, "rank {rank:?}");
        assert_eq!(fake.requests(), [group_request()]);
        assert_eq!(fake.phases(), [Phase::Probing, Phase::OtherHost]);
    }
}

#[tokio::test]
async fn the_primary_host_hosts_at_once_and_connects_locally() {
    let fake = Fake::new(ready(Some(0), true), &[false]);
    assert_eq!(run_fake(&fake).await, Ended::Hosting);
    assert_eq!(fake.started.load(Ordering::SeqCst), 1);
    assert!(fake.slept().is_empty());
    assert_eq!(fake.requests(), [local_request()]);
    assert_eq!(
        fake.phases(),
        [Phase::Probing, Phase::Starting, Phase::Hosting]
    );
    let last = fake.statuses.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last.mode, Some(Mode::Internet));
}

#[tokio::test]
async fn a_backup_waits_its_turn_then_hosts() {
    let mut fake = Fake::new(ready(Some(2), true), &[false, false]);
    fake.jitter = 500;
    assert_eq!(run_fake(&fake).await, Ended::Hosting);
    // 5 s × rank 2 + 0.5 s of jitter, then one more probe, then host.
    assert_eq!(fake.slept(), [Duration::from_millis(10_500)]);
    assert_eq!(fake.probed.load(Ordering::SeqCst), 2);
    assert_eq!(fake.started.load(Ordering::SeqCst), 1);
    assert_eq!(fake.requests(), [local_request()]);
    let waiting = fake.statuses.lock().unwrap()[1].clone();
    assert_eq!(waiting.phase, Phase::Waiting);
    assert_eq!(waiting.wait_ms, Some(10_500));
}

#[tokio::test]
async fn a_backup_joins_whoever_hosted_while_it_waited() {
    let fake = Fake::new(ready(Some(1), true), &[false, true]);
    assert_eq!(run_fake(&fake).await, Ended::Connecting);
    assert_eq!(fake.started.load(Ordering::SeqCst), 0);
    assert_eq!(fake.requests(), [group_request()]);
}

#[tokio::test]
async fn with_the_switch_off_a_host_never_hosts_by_itself() {
    let fake = Fake::new(ready(Some(0), false), &[false, false, true]);
    assert_eq!(run_fake(&fake).await, Ended::Connecting);
    assert_eq!(fake.started.load(Ordering::SeqCst), 0);
    assert_eq!(fake.slept(), [election::NON_HOST_RETRY; 2]);
    assert!(fake.phases().contains(&Phase::Nobody));
    assert!(fake.statuses.lock().unwrap().iter().all(|s| !s.auto_host));
}

#[tokio::test]
async fn a_member_waits_for_someone_to_host() {
    let fake = Fake::new(ready(None, true), &[false, true]);
    assert_eq!(run_fake(&fake).await, Ended::Connecting);
    assert_eq!(fake.started.load(Ordering::SeqCst), 0);
    assert_eq!(fake.slept(), [election::NON_HOST_RETRY]);
    assert_eq!(
        fake.phases(),
        [
            Phase::Probing,
            Phase::Nobody,
            Phase::Probing,
            Phase::OtherHost
        ]
    );
}

#[tokio::test]
async fn already_hosting_means_connect_locally_without_probing() {
    let mut fake = Fake::new(ready(Some(0), true), &[]);
    fake.hosting = Some(Mode::Tailscale);
    assert_eq!(run_fake(&fake).await, Ended::Hosting);
    assert_eq!(fake.probed.load(Ordering::SeqCst), 0);
    assert_eq!(fake.requests(), [local_request()]);
    let status = fake.statuses.lock().unwrap()[0].clone();
    assert_eq!(status.phase, Phase::Hosting);
    assert_eq!(status.mode, Some(Mode::Tailscale));
}

#[tokio::test]
async fn a_failed_start_is_shown_and_someone_else_may_host() {
    let mut fake = Fake::new(ready(Some(0), true), &[false, false, true]);
    fake.start_fails = true;
    assert_eq!(run_fake(&fake).await, Ended::Connecting);
    // Tried once, then behaved as a member: no second attempt.
    assert_eq!(fake.started.load(Ordering::SeqCst), 1);
    let statuses = fake.statuses.lock().unwrap().clone();
    let nobody = statuses.iter().find(|s| s.phase == Phase::Nobody).unwrap();
    assert_eq!(
        nobody.error.as_ref().map(CommandError::code),
        Some("server_not_found")
    );
    assert!(!nobody.auto_host);
    assert_eq!(fake.requests(), [group_request()]);
}

#[tokio::test]
async fn a_waiting_run_can_be_cancelled() {
    let mut fake = Fake::new(ready(None, true), &[]);
    fake.sleep_forever = true;
    let fake = Arc::new(fake);
    let cancel = CancellationToken::new();
    let task = {
        let (fake, cancel) = (Arc::clone(&fake), cancel.clone());
        tokio::spawn(async move { run(&*fake, &cancel).await })
    };
    while fake.slept().is_empty() {
        tokio::task::yield_now().await;
    }
    cancel.cancel();
    assert_eq!(task.await.unwrap(), Ended::Cancelled);
    assert!(fake.requests().is_empty());
}

#[test]
fn group_addresses() {
    assert!(is_group_address(HOST, MUMBLE_PORT, HOST));
    assert!(is_group_address("EXEMPLE.DuckDNS.org ", MUMBLE_PORT, HOST));
    assert!(is_group_address(LOCAL_HOST, MUMBLE_PORT, HOST));
    assert!(!is_group_address(HOST, 1234, HOST));
    assert!(!is_group_address("autre.exemple", MUMBLE_PORT, HOST));
}

#[test]
fn a_busy_session_is_not_dialled_twice() {
    let meta = |host: &str, status| SessionMeta {
        id: crate::state::ServerId::new(),
        label: String::new(),
        host: host.into(),
        port: MUMBLE_PORT,
        username: "Zoé".into(),
        cert_label: None,
        status,
    };
    let sessions = [
        meta(HOST, ConnectionStatus::Disconnected),
        meta(LOCAL_HOST, ConnectionStatus::Connecting),
    ];
    assert!(!session_busy(&sessions, HOST, MUMBLE_PORT));
    assert!(session_busy(&sessions, LOCAL_HOST, MUMBLE_PORT));
    assert!(!session_busy(&sessions, LOCAL_HOST, 1234));
    assert!(!session_busy(&[], HOST, MUMBLE_PORT));
}

#[test]
fn the_identity_is_the_login_s_or_the_default() {
    assert_eq!(identity_label(None), Some(DEFAULT_IDENTITY));
    let login = GroupLogin {
        username: "Zoé".into(),
        cert_label: Some("perso".into()),
    };
    assert_eq!(identity_label(Some(&login)), Some("perso"));
    let anonymous = GroupLogin {
        cert_label: None,
        ..login
    };
    assert_eq!(identity_label(Some(&anonymous)), None);
}

#[test]
fn a_connection_request_is_taken_once() {
    let state = ElectionState::default();
    assert_eq!(state.status().phase, Phase::Idle);
    *state.pending.lock().unwrap() = Some(local_request());
    assert_eq!(state.take_request(), Some(local_request()));
    assert_eq!(state.take_request(), None);
}

/// A run for the slot: counts how many are alive at once and logs its end.
fn counted_run(
    name: &'static str,
    alive: &Arc<AtomicUsize>,
    most: &Arc<AtomicUsize>,
    log: &Arc<StdMutex<Vec<String>>>,
) -> impl FnOnce(CancellationToken) -> JoinHandle<()> {
    let (alive, most, log) = (Arc::clone(alive), Arc::clone(most), Arc::clone(log));
    move |cancel| {
        let now = alive.fetch_add(1, Ordering::SeqCst) + 1;
        let _previous = most.fetch_max(now, Ordering::SeqCst);
        log.lock().unwrap().push(format!("start {name}"));
        tokio::spawn(async move {
            cancel.cancelled().await;
            log.lock().unwrap().push(format!("end {name}"));
            let _previous = alive.fetch_sub(1, Ordering::SeqCst);
        })
    }
}

#[tokio::test]
async fn runs_never_overlap() {
    let slot = RunSlot::default();
    let alive = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let log = Arc::new(StdMutex::new(Vec::new()));

    slot.replace(counted_run("a", &alive, &most, &log)).await;
    // A lost connection while a run is going starts nothing.
    assert!(
        !slot
            .start_if_idle(counted_run("b", &alive, &most, &log))
            .await
    );
    // A restart ends the first run before the next one starts.
    slot.replace(counted_run("c", &alive, &most, &log)).await;
    slot.stop().await;
    assert_eq!(most.load(Ordering::SeqCst), 1);
    assert_eq!(alive.load(Ordering::SeqCst), 0);
    assert_eq!(
        *log.lock().unwrap(),
        ["start a", "end a", "start c", "end c"]
    );
    // Once idle, a lost connection starts a run again.
    assert!(
        slot.start_if_idle(counted_run("d", &alive, &most, &log))
            .await
    );
    slot.stop().await;
}
