//! Extract locks and resolve leases: the [`LockBackend`]/[`LeaseBackend`]
//! seams, the pure TTL and member helpers, and the Valkey [`Store`] impls.
//!
//! The seams live next to their only implementation so the trait impls and
//! the scripts share one module. Lock policy (single-flight acquire/wait and
//! the reclaim pass) lives in `bakawatch-media`, generic over these traits.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::valkey::{Store, StoreError, keys};

/// Poll interval while a waiter watches for the lock or cache to clear.
pub const LOCK_WAIT_POLL: Duration = Duration::from_millis(150);

/// Heartbeat TTL: `ceil(timeout_ms / 2000) + 5`, clamped to 10–30 s.
#[must_use]
pub fn lock_heartbeat_ttl_secs(timeout_ms: u64) -> u64 {
    timeout_ms.div_ceil(2000).saturating_add(5).clamp(10, 30)
}

/// Port of `derivedExtractFailoverWaitMs`: `timeout_ms * 2 + 15 s`.
#[must_use]
pub fn extract_failover_wait_ms(timeout_ms: u64) -> u64 {
    timeout_ms.saturating_mul(2).saturating_add(15_000)
}

/// Heartbeat tick: a third of the TTL, at least every second.
#[must_use]
pub fn heartbeat_interval(ttl_secs: u64) -> Duration {
    Duration::from_millis((ttl_secs.saturating_mul(1000) / 3).max(1_000))
}

static LOCK_TOKEN_COUNTER: AtomicU64 = AtomicU64::new(0);
static LOCK_START_NS: std::sync::OnceLock<u128> = std::sync::OnceLock::new();

/// Unique-per-process lock token (owner check for renew/release).
#[must_use]
pub fn fresh_lock_token() -> String {
    let start = *LOCK_START_NS.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    });
    format!(
        "{start:x}-{}-{:x}",
        std::process::id(),
        LOCK_TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Failures from the extract-lock runner.
#[derive(Debug)]
pub enum LockError<BE, WE> {
    /// No cache hit and no lock within the failover budget.
    Timeout,
    /// A lock-backend command failed.
    Backend(BE),
    /// The winner's own `work` failed (the lock was still released).
    Work(WE),
}

impl<BE: std::fmt::Display, WE: std::fmt::Display> std::fmt::Display for LockError<BE, WE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "timed out waiting for clustered yt-dlp extract"),
            Self::Backend(err) => write!(f, "yt-dlp lock backend failed: {err}"),
            Self::Work(err) => write!(f, "yt-dlp extract failed: {err}"),
        }
    }
}

/// Storage seam behind the extract lock. Implemented for the store; tests
/// use the in-process test backend.
pub trait LockBackend: Sync {
    /// Backend error; any error fails the caller (never silent).
    type Error: std::fmt::Debug + Send;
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

/// Encode a reclaim-SET member: `roomId\titemId`.
#[must_use]
pub fn encode_pending_member(room_id: &str, item_id: &str) -> String {
    format!("{room_id}\t{item_id}")
}

/// Decode a reclaim-SET member: `None` for malformed members, which the
/// reclaim pass drops.
#[must_use]
pub fn parse_pending_member(member: &str) -> Option<(String, String)> {
    let idx = member.find('\t')?;
    if idx == 0 || idx + 1 >= member.len() {
        return None;
    }
    Some((member[..idx].to_owned(), member[idx + 1..].to_owned()))
}

/// Storage seam behind resolve leases. Extends [`LockBackend`] because
/// lease renew/release are the same compare-and-expire/delete steps on the
/// lease key; only the unconditional take-over write, the owner read, and
/// the pending-SET index are new.
pub trait LeaseBackend: LockBackend {
    /// Unconditional `SET EX` of the lease key (a new resolve takes over).
    fn write_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// The lease owner, or `None` when the lease is gone (abandoned).
    fn lease_owner(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Compare-and-expire: `true` when the caller still owns the lease.
    fn renew_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// Compare-and-delete the lease key.
    fn release_lease(
        &self,
        key: &str,
        token: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `SADD` the member and refresh the SET TTL (twice the lease TTL).
    fn track_pending(
        &self,
        member: &str,
        set_ttl_secs: u64,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `SREM` the member.
    fn untrack_pending(&self, member: &str)
    -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// All tracked members; empty when the SET is absent.
    fn pending_members(&self) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;
}

/// Item error reason recorded when a resolve is abandoned.
pub const RESOLVE_ABANDONED: &str = "resolve_abandoned";

/// Reclaim interval: `max(5 s, lock_ttl * 500 ms)`.
#[must_use]
pub fn reclaim_interval_ms(timeout_ms: u64) -> u64 {
    lock_heartbeat_ttl_secs(timeout_ms)
        .saturating_mul(500)
        .max(5_000)
}

/// What the caller did with an abandoned `(room, item)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReclaimDecision {
    /// The resolve was queued again; the new holder takes a fresh lease.
    Requeued,
    /// The item was marked error with reason [`RESOLVE_ABANDONED`].
    MarkedError,
    /// The item no longer needs a resolve (room/item gone, or not
    /// `resolving`): no re-run, no write, the member just leaves the SET.
    Dropped,
}

/// Counts from one reclaim pass.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReclaimOutcome {
    /// SET members scanned.
    pub scanned: usize,
    /// Members whose lease key is gone.
    pub abandoned: usize,
    /// Abandoned members the handler re-queued.
    pub requeued: usize,
    /// Abandoned members the handler marked error.
    pub marked_error: usize,
    /// Abandoned members the handler dropped (no longer resolving).
    pub dropped: usize,
    /// Malformed members dropped from the SET.
    pub dropped_malformed: usize,
}

/// Lua: renew the TTL only when `token` still owns the lock.
#[doc(hidden)]
pub const RENEW_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("EXPIRE", KEYS[1], ARGV[2])
end
return 0
"#;

/// Lua: delete the lock only when `token` still owns it.
#[doc(hidden)]
pub const RELEASE_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("DEL", KEYS[1])
end
return 0
"#;

/// Lua: `SADD` the member, then refresh the SET TTL (best-effort reclaim
/// index; the lease key itself is the liveness signal).
#[doc(hidden)]
pub const TRACK_SCRIPT: &str = r#"
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1
"#;

/// Lua: `SREM` the member.
#[doc(hidden)]
pub const UNTRACK_SCRIPT: &str = r#"return redis.call("SREM", KEYS[1], ARGV[1])"#;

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

impl LeaseBackend for Store {
    async fn write_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<(), StoreError> {
        self.set_with_ttl(key, token, ttl_secs).await
    }

    async fn lease_owner(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.get(key).await
    }

    async fn renew_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        LockBackend::renew(self, key, token, ttl_secs).await
    }

    async fn release_lease(&self, key: &str, token: &str) -> Result<(), StoreError> {
        LockBackend::release(self, key, token).await
    }

    async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), StoreError> {
        let ttl = set_ttl_secs.to_string();
        let _: i64 = self
            .eval(
                TRACK_SCRIPT,
                &[keys::ytdlp_pending_resolves()],
                &[member, ttl.as_str()],
            )
            .await?;
        Ok(())
    }

    async fn untrack_pending(&self, member: &str) -> Result<(), StoreError> {
        let _: i64 = self
            .eval(UNTRACK_SCRIPT, &[keys::ytdlp_pending_resolves()], &[member])
            .await?;
        Ok(())
    }

    async fn pending_members(&self) -> Result<Vec<String>, StoreError> {
        self.smembers(keys::ytdlp_pending_resolves()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_member_round_trip() {
        assert_eq!(encode_pending_member("r1", "i9"), "r1\ti9");
        assert_eq!(
            parse_pending_member("r1\ti9"),
            Some(("r1".to_owned(), "i9".to_owned()))
        );
        for bad in ["no-tab", "\ti", "r\t", "", "\t"] {
            assert_eq!(parse_pending_member(bad), None, "member={bad:?}");
        }
    }

    #[test]
    fn lock_ttl_formula_table() {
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
        assert_eq!(extract_failover_wait_ms(30_000), 75_000);
        assert_eq!(reclaim_interval_ms(30_000), 10_000);
        assert_eq!(reclaim_interval_ms(10_000), 5_000);
        assert_eq!(RESOLVE_ABANDONED, "resolve_abandoned");
    }
}
