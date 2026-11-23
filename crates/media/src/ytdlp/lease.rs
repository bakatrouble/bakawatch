//! Resolve lease for one playlist item.
//!
//! While a resolve for `room`/`item` runs, the holder owns
//! `media:ytdlp:resolve-lease:{room}:{item}` (same heartbeat rule as the
//! extract [`lock`](super::lock)) and registers `room\titem` in the
//! `media:ytdlp:pending-resolves` SET so the [`reclaim`](super::reclaim)
//! pass can find leases abandoned by a crash (no heartbeat past the TTL).
use std::time::Duration;

use super::heartbeat::HeartbeatGuard;
use bakawatch_store::repos::LeasesRepo;
use bakawatch_store::valkey::StoreError;
use bakawatch_store::valkey::keys;

pub use bakawatch_store::leases::{TRACK_SCRIPT, UNTRACK_SCRIPT};
pub use bakawatch_store::leases::{encode_pending_member, parse_pending_member};
use bakawatch_store::leases::{fresh_lock_token, heartbeat_interval, lock_heartbeat_ttl_secs};

/// A held resolve lease: the heartbeat renews the lease key until the guard
/// drops; [`finish`](Self::finish) additionally removes the lease key and
/// the reclaim-SET member.
pub struct ResolveLease {
    backend: LeasesRepo,
    room_id: String,
    item_id: String,
    token: String,
    heartbeat: HeartbeatGuard,
}

impl ResolveLease {
    /// Take the lease and start the heartbeat. The TTL and tick come from
    /// `YTDLP_TIMEOUT_MS` via [`begin`](Self::begin); this variant takes
    /// them directly so tests can use short intervals.
    pub async fn begin_with(
        backend: LeasesRepo,
        room_id: &str,
        item_id: &str,
        ttl_secs: u64,
        interval: Duration,
    ) -> Result<Self, StoreError> {
        let token = fresh_lock_token();
        let lease_key = keys::ytdlp_resolve_lease(room_id, item_id);
        // The reclaim index lives twice as long as one lease; the lease key
        // itself is the liveness signal.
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
        backend: LeasesRepo,
        room_id: &str,
        item_id: &str,
        timeout_ms: u64,
    ) -> Result<Self, StoreError> {
        let ttl = lock_heartbeat_ttl_secs(timeout_ms);
        Self::begin_with(backend, room_id, item_id, ttl, heartbeat_interval(ttl)).await
    }

    /// Stop the heartbeat and remove the lease key plus the reclaim-SET
    /// member. Consumes the guard so a resolve is finished exactly once.
    pub async fn finish(self) -> Result<(), StoreError> {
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
}
