//! Who hosts: the rules of `docs/HEBERGEMENT-AUTOMATIQUE.md`, step 4.
//!
//! - A server that answers always wins: everyone connects to it, even when a
//!   backup is the one hosting. The primary host arriving later does not take
//!   over, because that would cut the call.
//! - Nobody answers: the primary host (rank 0) hosts at once; the backup of
//!   rank *k* waits `5 s × k` plus 0 to 2 s of jitter, tries again once, then
//!   hosts; a member who is not in the host list never hosts and retries
//!   every 15 s.
//!
//! [`decide`] is pure; [`probe_reachable`] is the network half.

use std::time::Duration;

use tokio::net::{TcpStream, lookup_host};

/// Delay per backup rank.
pub const BACKUP_STEP: Duration = Duration::from_secs(5);
/// Largest jitter added to a backup's wait, in milliseconds.
pub const MAX_JITTER_MS: u64 = 2000;
/// How often a member who may not host checks again.
pub const NON_HOST_RETRY: Duration = Duration::from_secs(15);
/// Reachability probe budget (resolution and connection together).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(4);

/// What to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// A server answers: connect to it.
    Connect,
    /// Start hosting now.
    HostNow,
    /// Wait this long, probe again, then call [`decide`] with `attempt + 1`.
    WaitThenRetry(Duration),
    /// Not allowed to host: show "nobody is hosting yet" and probe again
    /// after [`NON_HOST_RETRY`].
    WaitForSomeoneToHost,
}

/// Decide from this member's rank in the host list (`None` = not a host),
/// whether the group's server answered, how many probes already failed
/// (`attempt`, starting at 0) and a random `jitter_ms` (clamped to
/// [`MAX_JITTER_MS`]; see [`random_jitter_ms`]).
pub fn decide(
    my_rank: Option<usize>,
    server_reachable: bool,
    attempt: u32,
    jitter_ms: u64,
) -> Decision {
    if server_reachable {
        return Decision::Connect;
    }
    match my_rank {
        None => Decision::WaitForSomeoneToHost,
        Some(0) => Decision::HostNow,
        Some(_) if attempt > 0 => Decision::HostNow,
        Some(rank) => {
            let rank = u32::try_from(rank).unwrap_or(u32::MAX);
            let base = BACKUP_STEP.saturating_mul(rank);
            let jitter = Duration::from_millis(jitter_ms.min(MAX_JITTER_MS));
            Decision::WaitThenRetry(base.saturating_add(jitter))
        }
    }
}

/// A uniformly random jitter in `0..=MAX_JITTER_MS`, so two backups of
/// the same rank (an edited file) do not start hosting at the same instant.
pub fn random_jitter_ms() -> u64 {
    rand::random::<u64>() % (MAX_JITTER_MS + 1)
}

/// Whether something accepts TCP connections on `host:port` within
/// `timeout` (resolution included).
///
/// Only a TCP connection is attempted: the certificate pinning that proves
/// it is the group's server happens in the real client connection right
/// after. A stray service on the port would make this return `true`, and
/// that connection would then fail visibly instead of a second server being
/// started.
pub async fn probe_reachable(host: &str, port: u16, timeout: Duration) -> bool {
    let attempt = async {
        let Ok(addrs) = lookup_host((host, port)).await else {
            return false;
        };
        for addr in addrs {
            if TcpStream::connect(addr).await.is_ok() {
                return true;
            }
        }
        false
    };
    tokio::time::timeout(timeout, attempt)
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn decision_table() {
        use Decision::*;
        let cases: &[(Option<usize>, bool, u32, u64, Decision)] = &[
            // A reachable server always means connect, whoever we are.
            (Some(0), true, 0, 0, Connect),
            (Some(0), true, 5, 0, Connect),
            (Some(3), true, 0, 0, Connect),
            (None, true, 0, 0, Connect),
            // Primary host: at once.
            (Some(0), false, 0, 0, HostNow),
            (Some(0), false, 0, 1500, HostNow),
            // Backups: 5 s × rank + jitter, then one more try, then host.
            (Some(1), false, 0, 0, WaitThenRetry(secs(5))),
            (
                Some(1),
                false,
                0,
                1500,
                WaitThenRetry(Duration::from_millis(6500)),
            ),
            (Some(2), false, 0, 2000, WaitThenRetry(secs(12))),
            (Some(3), false, 0, 0, WaitThenRetry(secs(15))),
            (Some(1), false, 1, 0, HostNow),
            (Some(3), false, 1, 700, HostNow),
            // Jitter is clamped to 2 s.
            (Some(1), false, 0, 60_000, WaitThenRetry(secs(7))),
            // Not a host: never hosts.
            (None, false, 0, 0, WaitForSomeoneToHost),
            (None, false, 10, 0, WaitForSomeoneToHost),
        ];
        for &(rank, reachable, attempt, jitter, expected) in cases {
            assert_eq!(
                decide(rank, reachable, attempt, jitter),
                expected,
                "rank={rank:?} reachable={reachable} attempt={attempt} jitter={jitter}"
            );
        }
    }

    #[test]
    fn huge_rank_does_not_overflow() {
        assert!(matches!(
            decide(Some(usize::MAX), false, 0, 0),
            Decision::WaitThenRetry(_)
        ));
    }

    #[test]
    fn jitter_stays_in_range() {
        for _ in 0..1000 {
            assert!(random_jitter_ms() <= MAX_JITTER_MS);
        }
    }

    #[tokio::test]
    async fn probe_sees_a_listener_and_its_absence() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(probe_reachable("127.0.0.1", port, secs(2)).await);
        drop(listener);
        assert!(!probe_reachable("127.0.0.1", port, secs(2)).await);
    }

    #[tokio::test]
    async fn probe_fails_on_unresolvable_name() {
        assert!(!probe_reachable("nom-inexistant.invalid", 64738, secs(2)).await);
    }
}
