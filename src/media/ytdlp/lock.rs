//! Single-flight extract lock for yt-dlp URLs (N02, PLAN §4).
//!
//! Before an extract, the winner takes `media:ytdlp:lock:{hash}` with
//! `SET NX` and a TTL from [`lock_heartbeat_ttl_secs`] (a port of
//! `derivedLockHeartbeatTtlSeconds`, old `policy.ts:45-48`). Losers poll the
//! shared cache ([`LOCK_WAIT_POLL`]) for up to
//! [`extract_failover_wait_ms`] (`2 * timeout + 15 s`) and proceed once the
//! cache fills or the lock clears. The holder renews the TTL with a
//! [`HeartbeatGuard`](super::heartbeat::HeartbeatGuard) that stops on drop,
//! so a crash lets the TTL expire and a waiter take over.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
use std::fmt::{Debug, Display};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::heartbeat::HeartbeatGuard;
use crate::storage::valkey::{Store, StoreError, keys};

/// Poll interval while a waiter watches for the lock or cache to clear
/// (old `extract-lock.ts` `WAIT_POLL_MS`).
pub const LOCK_WAIT_POLL: Duration = Duration::from_millis(150);

/// Lua: renew the TTL only when `token` still owns the lock
/// (old `lease-lua.ts` `RENEW_SCRIPT`). Shared by [`Store`] and the
/// in-process `KevyStore` test backend.
#[doc(hidden)]
pub const RENEW_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("EXPIRE", KEYS[1], ARGV[2])
end
return 0
"#;

/// Lua: delete the lock only when `token` still owns it
/// (old `lease-lua.ts` `RELEASE_SCRIPT`). Shared by [`Store`] and the
/// in-process `KevyStore` test backend.
#[doc(hidden)]
pub const RELEASE_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("DEL", KEYS[1])
end
return 0
"#;

/// Port of `derivedLockHeartbeatTtlSeconds` (old `policy.ts:45-48`):
/// `ceil(timeout_ms / 2000) + 5`, clamped to 10–30 s.
#[must_use]
pub fn lock_heartbeat_ttl_secs(timeout_ms: u64) -> u64 {
    timeout_ms.div_ceil(2000).saturating_add(5).clamp(10, 30)
}

/// Port of `derivedExtractFailoverWaitMs`: `timeout_ms * 2 + 15 s`.
#[must_use]
pub fn extract_failover_wait_ms(timeout_ms: u64) -> u64 {
    timeout_ms.saturating_mul(2).saturating_add(15_000)
}

/// Heartbeat tick: a third of the TTL, at least every second
/// (old `extract-lock.ts`: `Math.max(1_000, ttl * 1000 / 3)`).
#[must_use]
pub fn heartbeat_interval(ttl_secs: u64) -> Duration {
    Duration::from_millis((ttl_secs.saturating_mul(1000) / 3).max(1_000))
}

/// Failures from [`with_extract_lock`].
#[derive(Debug)]
pub enum LockError<BE, WE> {
    /// No cache hit and no lock within the failover budget.
    Timeout,
    /// A lock-backend command failed.
    Backend(BE),
    /// The winner's own `work` failed (the lock was still released).
    Work(WE),
}

impl<BE: Display, WE: Display> Display for LockError<BE, WE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "timed out waiting for clustered yt-dlp extract"),
            Self::Backend(err) => write!(f, "yt-dlp lock backend failed: {err}"),
            Self::Work(err) => write!(f, "yt-dlp extract failed: {err}"),
        }
    }
}

/// Storage seam behind the extract lock. Implemented for [`Store`];
/// tests use the in-process test backend. No Valkey is needed to test the logic.
pub trait LockBackend: Sync {
    /// Backend error; any error fails the caller (never silent).
    type Error: Debug + Send;
    /// `SET NX EX`: `true` when this caller won the key.
    fn try_acquire(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// Compare-and-expire: `true` when the caller still owns the key.
    fn renew(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// Compare-and-delete: no-op when the caller no longer owns the key.
    fn release(
        &self,
        key: &str,
        token: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

impl LockBackend for Store {
    type Error = StoreError;

    async fn try_acquire(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        self.set_nx_with_ttl(key, token, ttl_secs).await
    }

    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        let ttl = ttl_secs.to_string();
        let renewed: i64 = self
            .eval(RENEW_SCRIPT, &[key], &[token, ttl.as_str()])
            .await?;
        Ok(renewed == 1)
    }

    async fn release(&self, key: &str, token: &str) -> Result<(), StoreError> {
        let _: i64 = self.eval(RELEASE_SCRIPT, &[key], &[token]).await?;
        Ok(())
    }
}

static LOCK_TOKEN_COUNTER: AtomicU64 = AtomicU64::new(0);
static LOCK_START_NS: std::sync::OnceLock<u128> = std::sync::OnceLock::new();

/// Unique-per-process lock token (owner check for renew/release).
pub(crate) fn fresh_lock_token() -> String {
    let start = *LOCK_START_NS.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    });
    format!(
        "{start:x}-{}-{:x}",
        std::process::id(),
        LOCK_TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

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
    use std::sync::{Arc, Mutex};

    use super::kevy_store::KevyStore;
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
        // Failover budget: 2 x timeout + 15 s (old `policy.ts`).
        assert_eq!(extract_failover_wait_ms(30_000), 75_000);
        assert_eq!(extract_failover_wait_ms(0), 15_000);
        // Heartbeat tick: TTL/3, floored at 1 s.
        assert_eq!(heartbeat_interval(20), Duration::from_millis(6_666));
        assert_eq!(heartbeat_interval(10), Duration::from_millis(3_333));
        assert_eq!(heartbeat_interval(1), Duration::from_millis(1_000));
    }

    #[tokio::test]
    async fn contention_waits_then_reads_cache() {
        let backend = KevyStore::default();
        // Another "process" holds the lock; the shared cache fills later.
        backend
            .try_acquire("media:ytdlp:lock:abc", "holder", 30)
            .await
            .expect("holder acquires");
        let cache: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let work_ran = Arc::new(AtomicU64::new(0));
        let waiter = {
            let (backend, cache, work_ran) = (backend.clone(), cache.clone(), work_ran.clone());
            tokio::spawn(async move {
                with_extract_lock_impl(
                    &backend,
                    "abc",
                    30,
                    Duration::from_secs(5),
                    Duration::from_millis(10),
                    || {
                        let cache = cache.clone();
                        async move { Ok::<_, String>(cache.lock().expect("cache").clone()) }
                    },
                    || {
                        work_ran.fetch_add(1, Ordering::SeqCst);
                        async { Ok::<_, String>("work".to_owned()) }
                    },
                )
                .await
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        *cache.lock().expect("cache") = Some("cached".to_owned());
        backend
            .release("media:ytdlp:lock:abc", "holder")
            .await
            .expect("holder releases");
        let got = waiter.await.expect("waiter joins").expect("waiter wins");
        assert_eq!(got, "cached");
        assert_eq!(work_ran.load(Ordering::SeqCst), 0, "work must not run");
    }

    #[tokio::test]
    async fn waiter_times_out_when_lock_never_clears() {
        let backend = KevyStore::default();
        backend
            .try_acquire("media:ytdlp:lock:stuck", "holder", 30)
            .await
            .expect("holder acquires");
        let work_ran = Arc::new(AtomicU64::new(0));
        let err = with_extract_lock_impl(
            &backend,
            "stuck",
            30,
            Duration::from_millis(120),
            Duration::from_millis(10),
            || async { Ok::<_, String>(None::<String>) },
            || {
                work_ran.fetch_add(1, Ordering::SeqCst);
                async { Ok::<_, String>(String::new()) }
            },
        )
        .await
        .expect_err("budget must expire");
        assert!(matches!(err, LockError::Timeout));
        assert_eq!(work_ran.load(Ordering::SeqCst), 0, "work must not run");
    }

    /// Live Valkey round-trip. Ignored by default; run with
    /// `VALKEY_URL=redis://127.0.0.1:6379 cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "needs a live Valkey; run with VALKEY_URL set and --ignored"]
    async fn live_valkey_lock_roundtrip() {
        let url =
            std::env::var("VALKEY_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
        let Ok(store) = Store::connect(&url).await else {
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
