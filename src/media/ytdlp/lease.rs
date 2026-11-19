//! Resolve lease for one playlist item (N02, PLAN §4).
//!
//! While a resolve for `room`/`item` runs, the holder owns
//! `media:ytdlp:resolve-lease:{room}:{item}` (same heartbeat rule as the
//! extract [`lock`](super::lock)) and registers `room\titem` in the
//! `media:ytdlp:pending-resolves` SET so the [`reclaim`](super::reclaim)
//! pass can find leases abandoned by a crash (no heartbeat past the TTL).

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
use std::future::Future;
use std::time::Duration;

use super::heartbeat::HeartbeatGuard;
use super::lock::{LockBackend, fresh_lock_token, heartbeat_interval, lock_heartbeat_ttl_secs};
use crate::storage::valkey::{Store, StoreError, keys};

/// Lua: `SADD` the member, then refresh the SET TTL (best-effort reclaim
/// index; the lease key itself is the liveness signal). Shared by
/// [`Store`] and the in-process `KevyStore` test backend.
#[doc(hidden)]
pub const TRACK_SCRIPT: &str = r#"
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1
"#;

/// Lua: `SREM` the member. Shared by [`Store`] and the in-process
/// `KevyStore` test backend.
#[doc(hidden)]
pub const UNTRACK_SCRIPT: &str = r#"return redis.call("SREM", KEYS[1], ARGV[1])"#;

/// Encode a reclaim-SET member (old `resolve-lease.ts`
/// `encodePendingMember`): `roomId\titemId`.
#[must_use]
pub fn encode_pending_member(room_id: &str, item_id: &str) -> String {
    format!("{room_id}\t{item_id}")
}

/// Decode a reclaim-SET member (old `resolve-lease.ts`
/// `parsePendingMember`): `None` for malformed members, which the reclaim
/// pass drops.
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
/// the pending-SET index are new. Implemented for [`Store`];
/// [`reclaim`](super::reclaim) and tests share the in-process test backend.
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

/// A held resolve lease: the heartbeat renews the lease key until the guard
/// drops; [`finish`](Self::finish) additionally removes the lease key and
/// the reclaim-SET member.
pub struct ResolveLease<B> {
    backend: B,
    room_id: String,
    item_id: String,
    token: String,
    heartbeat: HeartbeatGuard,
}

impl<B> ResolveLease<B>
where
    B: LeaseBackend + Clone + Send + 'static,
{
    /// Take the lease and start the heartbeat. The TTL and tick come from
    /// `YTDLP_TIMEOUT_MS` via [`begin`](Self::begin); this variant takes
    /// them directly so tests can use short intervals.
    pub async fn begin_with(
        backend: B,
        room_id: &str,
        item_id: &str,
        ttl_secs: u64,
        interval: Duration,
    ) -> Result<Self, B::Error> {
        let token = fresh_lock_token();
        let lease_key = keys::ytdlp_resolve_lease(room_id, item_id);
        // The reclaim index lives twice as long as one lease (old
        // `resolve-lease.ts` `pendingSetTtlSeconds`); the lease key itself
        // is the liveness signal.
        backend
            .track_pending(
                &encode_pending_member(room_id, item_id),
                ttl_secs.saturating_mul(2),
            )
            .await?;
        backend.write_lease(&lease_key, &token, ttl_secs).await?;
        let heartbeat = HeartbeatGuard::start(
            backend.clone(),
            lease_key,
            token.clone(),
            ttl_secs,
            interval,
        );
        Ok(Self {
            backend,
            room_id: room_id.to_owned(),
            item_id: item_id.to_owned(),
            token,
            heartbeat,
        })
    }

    /// Take the lease with the heartbeat rule derived from `timeout_ms`
    /// (`YTDLP_TIMEOUT_MS`).
    pub async fn begin(
        backend: B,
        room_id: &str,
        item_id: &str,
        timeout_ms: u64,
    ) -> Result<Self, B::Error> {
        let ttl = lock_heartbeat_ttl_secs(timeout_ms);
        Self::begin_with(backend, room_id, item_id, ttl, heartbeat_interval(ttl)).await
    }

    /// Stop the heartbeat and remove the lease key plus the reclaim-SET
    /// member. Consumes the guard so a resolve is finished exactly once.
    pub async fn finish(self) -> Result<(), B::Error> {
        let Self {
            backend,
            room_id,
            item_id,
            token,
            heartbeat,
        } = self;
        drop(heartbeat);
        backend
            .release_lease(&keys::ytdlp_resolve_lease(&room_id, &item_id), &token)
            .await?;
        backend
            .untrack_pending(&encode_pending_member(&room_id, &item_id))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::kevy_store::KevyStore;
    #[test]
    fn pending_member_round_trip() {
        assert_eq!(encode_pending_member("r1", "i9"), "r1\ti9");
        assert_eq!(
            parse_pending_member("r1\ti9"),
            Some(("r1".to_owned(), "i9".to_owned()))
        );
        // Malformed members are dropped by the reclaim pass.
        for bad in ["no-tab", "\ti", "r\t", "", "\t"] {
            assert_eq!(parse_pending_member(bad), None, "member={bad:?}");
        }
        // Extra tabs stay in the item half (first tab splits).
        assert_eq!(
            parse_pending_member("r\ti\tx"),
            Some(("r".to_owned(), "i\tx".to_owned()))
        );
    }

    #[tokio::test]
    async fn begin_registers_lease_and_member_then_finish_clears() {
        let backend = KevyStore::default();
        let lease_key = keys::ytdlp_resolve_lease("r1", "i9");
        let guard =
            ResolveLease::begin_with(backend.clone(), "r1", "i9", 30, Duration::from_millis(20))
                .await
                .expect("begin");
        assert!(backend.get(&lease_key).is_some());
        assert!(
            backend
                .set_members(keys::ytdlp_pending_resolves())
                .contains(&"r1\ti9".to_owned())
        );
        assert!(
            backend.ttl(keys::ytdlp_pending_resolves()).unwrap_or(0) >= 59,
            "pending SET carries the doubled TTL"
        );
        guard.finish().await.expect("finish");
        assert!(backend.get(&lease_key).is_none());
        assert!(
            !backend
                .set_members(keys::ytdlp_pending_resolves())
                .contains(&"r1\ti9".to_owned())
        );
    }

    #[tokio::test]
    async fn lease_heartbeat_renews_and_stops_on_drop() {
        let backend = KevyStore::default();
        let guard =
            ResolveLease::begin_with(backend.clone(), "r1", "i9", 30, Duration::from_millis(20))
                .await
                .expect("begin");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            backend.renew_count() >= 2,
            "heartbeat must renew, got {}",
            backend.renew_count()
        );
        drop(guard);
        let frozen = backend.renew_count();
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(
            backend.renew_count(),
            frozen,
            "drop must stop the heartbeat"
        );
    }
}
