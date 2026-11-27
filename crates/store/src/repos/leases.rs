//! Lock and lease repo: ephemeral Valkey state behind the domain seams.
//! Each delegates to the Valkey impl that owns the commands. The pure
//! lock/lease helpers (TTLs, heartbeats, tokens, pending-resolve members) and
//! the reclaim types live here too.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::valkey::{self, StoreError};

/// Single-flight locks and resolve leases, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct LeasesRepo {
    pub(crate) cache: valkey::Store,
}

impl LeasesRepo {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }
}

impl LeasesRepo {
    pub async fn try_acquire(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        self.cache.try_acquire(key, token, ttl_secs).await
    }

    pub async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        self.cache.renew(key, token, ttl_secs).await
    }

    pub async fn release(&self, key: &str, token: &str) -> Result<(), StoreError> {
        self.cache.release(key, token).await
    }
}

impl LeasesRepo {
    pub async fn write_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), StoreError> {
        self.cache.write_lease(key, token, ttl_secs).await
    }

    pub async fn lease_owner(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.cache.lease_owner(key).await
    }

    pub async fn renew_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        self.cache.renew_lease(key, token, ttl_secs).await
    }

    pub async fn release_lease(&self, key: &str, token: &str) -> Result<(), StoreError> {
        self.cache.release_lease(key, token).await
    }

    pub async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), StoreError> {
        self.cache.track_pending(member, set_ttl_secs).await
    }

    pub async fn untrack_pending(&self, member: &str) -> Result<(), StoreError> {
        self.cache.untrack_pending(member).await
    }

    pub async fn pending_members(&self) -> Result<Vec<String>, StoreError> {
        self.cache.pending_members().await
    }
}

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
