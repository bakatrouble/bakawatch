//! Single-flight extract lock for yt-dlp URLs (N02, PLAN §4).
//!
//! Before an extract, the winner takes `media:ytdlp:lock:{hash}` with
//! `SET NX` and a TTL from [`lock_heartbeat_ttl_secs`]. Losers poll the
//! shared cache ([`LOCK_WAIT_POLL`]) for up to
//! [`extract_failover_wait_ms`] (`2 * timeout + 15 s`) and proceed once the
//! cache fills or the lock clears. The holder renews the TTL with a
//! [`HeartbeatGuard`](super::heartbeat::HeartbeatGuard) that stops on drop,
//! so a crash lets the TTL expire and a waiter take over.
use std::fmt::Debug;
use std::future::Future;
use std::time::Duration;

use super::heartbeat::HeartbeatGuard;
use bakasync_store::valkey::keys;

pub use bakasync_domain::leases::{
    LOCK_WAIT_POLL, LockBackend, LockError, extract_failover_wait_ms, fresh_lock_token,
    heartbeat_interval, lock_heartbeat_ttl_secs,
};
pub use bakasync_store::leases::{RELEASE_SCRIPT, RENEW_SCRIPT};

/// Cluster-wide single-flight for a URL hash: only the lock holder runs
/// `work`; waiters poll `read_ready` (the shared cache) and the lock until
/// `wait_budget` elapses. The TTL and budget are already derived; this is
/// the testable core — [`with_extract_lock`] derives them from
/// `YTDLP_TIMEOUT_MS`.
#[allow(clippy::too_many_arguments)]
pub async fn with_extract_lock_impl<B, T, R, W, RFut, WFut, WE>(
    backend: &B,
    url_hash: &str,
    ttl_secs: u64,
    wait_budget: Duration,
    poll: Duration,
    mut read_ready: R,
    work: W,
) -> Result<T, LockError<B::Error, WE>>
where
    B: LockBackend + Clone + Send + 'static,
    R: FnMut() -> RFut,
    RFut: Future<Output = Result<Option<T>, B::Error>> + Send,
    W: FnOnce() -> WFut,
    WFut: Future<Output = Result<T, WE>> + Send,
    WE: Debug + Send,
{
    let lock_key = keys::ytdlp_lock(url_hash);
    let deadline = tokio::time::Instant::now() + wait_budget;
    loop {
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        if let Some(hit) = read_ready().await.map_err(LockError::Backend)? {
            return Ok(hit);
        }
        let token = fresh_lock_token();
        let acquired = backend
            .try_acquire(&lock_key, &token, ttl_secs)
            .await
            .map_err(LockError::Backend)?;
        if acquired {
            let guard = HeartbeatGuard::start(
                backend.clone(),
                lock_key.clone(),
                token.clone(),
                ttl_secs,
                heartbeat_interval(ttl_secs),
            );
            // A success may have landed while winning the lock.
            if let Some(hit) = read_ready().await.map_err(LockError::Backend)? {
                guard.stop();
                if let Err(err) = backend.release(&lock_key, &token).await {
                    tracing::warn!(lock = %lock_key, err = ?err, "yt-dlp lock release failed");
                }
                return Ok(hit);
            }
            let outcome = work().await;
            guard.stop();
            // Best-effort: the TTL expiry reclaims a lock we fail to release.
            if let Err(err) = backend.release(&lock_key, &token).await {
                tracing::warn!(lock = %lock_key, err = ?err, "yt-dlp lock release failed");
            }
            return outcome.map_err(LockError::Work);
        }
        tokio::time::sleep(poll).await;
    }
    if let Some(hit) = read_ready().await.map_err(LockError::Backend)? {
        return Ok(hit);
    }
    Err(LockError::Timeout)
}

/// Run `work` under the extract lock for `url_hash`, deriving the lock TTL
/// and failover budget from `YTDLP_TIMEOUT_MS`.
pub async fn with_extract_lock<B, T, R, W, RFut, WFut, WE>(
    backend: &B,
    url_hash: &str,
    timeout_ms: u64,
    read_ready: R,
    work: W,
) -> Result<T, LockError<B::Error, WE>>
where
    B: LockBackend + Clone + Send + 'static,
    R: FnMut() -> RFut,
    RFut: Future<Output = Result<Option<T>, B::Error>> + Send,
    W: FnOnce() -> WFut,
    WFut: Future<Output = Result<T, WE>> + Send,
    WE: Debug + Send,
{
    with_extract_lock_impl(
        backend,
        url_hash,
        lock_heartbeat_ttl_secs(timeout_ms),
        Duration::from_millis(extract_failover_wait_ms(timeout_ms)),
        LOCK_WAIT_POLL,
        read_ready,
        work,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_ttl_formula_table() {
        // Port of `derivedLockHeartbeatTtlSeconds`: ceil(ms/2000)+5 in 10–30.
        let cases = [
            (0, 10),
            (1_000, 10),
            (5_000, 10),
            (10_000, 10),
            (20_000, 15),
            (30_000, 20),
            (60_000, 30),
            (120_000, 30),
            (u64::MAX, 30),
        ];
        for (timeout_ms, expected) in cases {
            assert_eq!(
                lock_heartbeat_ttl_secs(timeout_ms),
                expected,
                "timeout_ms={timeout_ms}"
            );
        }
        // Failover budget: 2 x timeout + 15 s.
        assert_eq!(extract_failover_wait_ms(30_000), 75_000);
        assert_eq!(extract_failover_wait_ms(0), 15_000);
        // Heartbeat tick: TTL/3, floored at 1 s.
        assert_eq!(heartbeat_interval(20), Duration::from_millis(6_666));
        assert_eq!(heartbeat_interval(10), Duration::from_millis(3_333));
        assert_eq!(heartbeat_interval(1), Duration::from_millis(1_000));
    }

    /// Live Valkey round-trip. Ignored by default; run with
    /// `VALKEY_URL=redis://127.0.0.1:6379 cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "needs a live Valkey; run with VALKEY_URL set and --ignored"]
    async fn live_valkey_lock_roundtrip() {
        let url =
            std::env::var("VALKEY_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
        let Ok(store) = bakasync_store::test_helpers::connect_store(&url).await else {
            eprintln!("SKIP: no Valkey at {url}");
            return;
        };
        let hash = format!("live-{}", std::process::id());
        let key = keys::ytdlp_lock(&hash);
        let ttl = lock_heartbeat_ttl_secs(30_000);
        assert!(store.try_acquire(&key, "a", ttl).await.expect("acquire"));
        assert!(!store.try_acquire(&key, "b", ttl).await.expect("re-acquire"));
        assert!(store.renew(&key, "a", ttl).await.expect("renew"));
        assert!(!store.renew(&key, "b", ttl).await.expect("foreign renew"));
        store.release(&key, "a").await.expect("release");
        assert!(
            store
                .try_acquire(&key, "b", ttl)
                .await
                .expect("after release")
        );
        store.release(&key, "b").await.expect("cleanup release");
        store.del(&key).await.expect("cleanup del");
    }
}
