//! Single-flight extract lock for yt-dlp URLs.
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
use bakawatch_store::Store;
use bakawatch_store::valkey::StoreError;
use bakawatch_store::valkey::keys;

pub use bakawatch_store::leases::{
    LOCK_WAIT_POLL, LockError, extract_failover_wait_ms, fresh_lock_token, heartbeat_interval,
    lock_heartbeat_ttl_secs,
};
pub use bakawatch_store::leases::{RELEASE_SCRIPT, RENEW_SCRIPT};

/// Release the lock, best-effort: the TTL expiry reclaims a lock we fail to
/// release.
async fn release_lock(store: &Store, lock_key: &str, token: &str) {
    if let Err(err) = store.leases.release(lock_key, token).await {
        tracing::warn!(lock = %lock_key, err = ?err, "yt-dlp lock release failed");
    }
}

/// Run `work` as the lock holder, re-checking the cache once after the
/// acquire won, and releasing the lock once the holder is done.
async fn run_as_holder<T, R, W, RFut, WFut, WE>(
    store: &Store,
    lock_key: &str,
    token: &str,
    ttl_secs: u64,
    mut read_ready: R,
    work: W,
) -> Result<T, LockError<StoreError, WE>>
where
    R: FnMut() -> RFut,
    RFut: Future<Output = Result<Option<T>, StoreError>> + Send,
    W: FnOnce() -> WFut,
    WFut: Future<Output = Result<T, WE>> + Send,
    WE: Debug + Send,
{
    let guard = HeartbeatGuard::start(
        store.clone(),
        lock_key.to_owned(),
        token.to_owned(),
        ttl_secs,
        heartbeat_interval(ttl_secs),
    );
    // A success may have landed while winning the lock.
    if let Some(hit) = read_ready().await.map_err(LockError::Backend)? {
        guard.stop();
        release_lock(store, lock_key, token).await;
        return Ok(hit);
    }
    let outcome = work().await;
    guard.stop();
    release_lock(store, lock_key, token).await;
    outcome.map_err(LockError::Work)
}

/// Cluster-wide single-flight for a URL hash: only the lock holder runs
/// `work`; waiters poll `read_ready` (the shared cache) and the lock until
/// `wait_budget` elapses. The TTL and budget are already derived; this is
/// the testable core — [`with_extract_lock`] derives them from
/// `YTDLP_TIMEOUT_MS`.
#[allow(
    clippy::too_many_arguments,
    reason = "lock wrapper takes the store, key, and closure set; splitting it hides the locking order"
)]
pub async fn with_extract_lock_impl<T, R, W, RFut, WFut, WE>(
    store: &Store,
    url_hash: &str,
    ttl_secs: u64,
    wait_budget: Duration,
    poll: Duration,
    mut read_ready: R,
    work: W,
) -> Result<T, LockError<StoreError, WE>>
where
    R: FnMut() -> RFut,
    RFut: Future<Output = Result<Option<T>, StoreError>> + Send,
    W: FnOnce() -> WFut,
    WFut: Future<Output = Result<T, WE>> + Send,
    WE: Debug + Send,
{
    let lock_key = keys::ytdlp_lock(url_hash);
    let deadline = tokio::time::Instant::now() + wait_budget;
    while tokio::time::Instant::now() < deadline {
        if let Some(hit) = read_ready().await.map_err(LockError::Backend)? {
            return Ok(hit);
        }
        let token = fresh_lock_token();
        let acquired = store
            .leases
            .try_acquire(&lock_key, &token, ttl_secs)
            .await
            .map_err(LockError::Backend)?;
        if acquired {
            return run_as_holder(store, &lock_key, &token, ttl_secs, read_ready, work).await;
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
pub async fn with_extract_lock<T, R, W, RFut, WFut, WE>(
    store: &Store,
    url_hash: &str,
    timeout_ms: u64,
    read_ready: R,
    work: W,
) -> Result<T, LockError<StoreError, WE>>
where
    R: FnMut() -> RFut,
    RFut: Future<Output = Result<Option<T>, StoreError>> + Send,
    W: FnOnce() -> WFut,
    WFut: Future<Output = Result<T, WE>> + Send,
    WE: Debug + Send,
{
    with_extract_lock_impl(
        store,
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

    /// Live Valkey round-trip on a fresh keyspace. Needs `VALKEY_TEST_URL`
    /// (the test helper panics when it is unset).
    #[tokio::test]
    async fn live_valkey_lock_roundtrip() {
        let leases = bakawatch_store::test_helpers::live_store().await.leases;
        let hash = format!("live-{}", std::process::id());
        let key = keys::ytdlp_lock(&hash);
        let ttl = lock_heartbeat_ttl_secs(30_000);
        assert!(leases.try_acquire(&key, "a", ttl).await.expect("acquire"));
        assert!(
            !leases
                .try_acquire(&key, "b", ttl)
                .await
                .expect("re-acquire")
        );
        assert!(leases.renew(&key, "a", ttl).await.expect("renew"));
        assert!(!leases.renew(&key, "b", ttl).await.expect("foreign renew"));
        leases.release(&key, "a").await.expect("release");
        assert!(
            leases
                .try_acquire(&key, "b", ttl)
                .await
                .expect("after release")
        );
        leases.release(&key, "b").await.expect("cleanup release");
    }
}
