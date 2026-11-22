//! Room registry: which sockets are in which room (in-process, T09).
//!
//! Fan-out itself stays on the shared broadcast [`Fanout`](super::Fanout);
//! every socket filters incoming [`FanoutEvent`](super::FanoutEvent)s by its
//! own joined rooms. The registry is the membership side of that: joins and
//! disconnects update it, the per-room presence ticker reads it to know when
//! a room went quiet, and tests assert on it.

use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use tokio::sync::RwLock;

/// Opaque per-socket id, allocated by [`RoomRegistry::alloc_socket`].
pub type SocketId = u64;

/// Room id → member socket ids, plus the per-room ticker guard.
#[derive(Clone, Debug, Default)]
pub struct RoomRegistry {
    inner: Arc<RwLock<HashMap<String, HashSet<SocketId>>>>,
    tickers: Arc<Mutex<HashSet<String>>>,
    next_id: Arc<AtomicU64>,
}

impl RoomRegistry {
    /// Allocate a fresh socket id.
    #[must_use]
    pub fn alloc_socket(&self) -> SocketId {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Record `socket` as a member of `room`.
    pub async fn join(&self, room: &str, socket: SocketId) {
        self.inner
            .write()
            .await
            .entry(room.to_owned())
            .or_default()
            .insert(socket);
    }

    /// Remove `socket` from every room. Called on disconnect; empty rooms
    /// stay (rooms have no TTL, `PLAN.md` §2.4) but their ticker exits.
    pub async fn leave_all(&self, socket: SocketId) {
        let mut inner = self.inner.write().await;
        inner.retain(|_, members| {
            members.remove(&socket);
            !members.is_empty()
        });
    }

    /// Whether `room` currently has members.
    pub async fn is_empty(&self, room: &str) -> bool {
        self.inner
            .read()
            .await
            .get(room)
            .is_none_or(HashSet::is_empty)
    }

    /// Every room id with at least one member (SYNC-160 sweep liveness).
    pub async fn live_rooms(&self) -> HashSet<String> {
        self.inner
            .read()
            .await
            .iter()
            .filter(|(_, members)| !members.is_empty())
            .map(|(room, _)| room.clone())
            .collect()
    }

    /// Member count of `room` (0 when unknown). Used by tests.
    pub async fn member_count(&self, room: &str) -> usize {
        self.inner.read().await.get(room).map_or(0, HashSet::len)
    }

    /// Remove `socket` from one room. Empty rooms are dropped (same as
    /// [`leave_all`](Self::leave_all): membership only, the room persists).
    pub async fn leave(&self, room: &str, socket: SocketId) {
        let mut inner = self.inner.write().await;
        if let Some(members) = inner.get_mut(room) {
            members.remove(&socket);
            if members.is_empty() {
                inner.remove(room);
            }
        }
    }

    /// Drop the room entry immediately after deletion (T25). Closing
    /// sockets call [`leave_all`](Self::leave_all) on disconnect, which is
    /// a no-op afterwards.
    pub async fn remove_room(&self, room: &str) {
        self.inner.write().await.remove(room);
    }

    /// Claim the per-room ticker: `true` when this caller must spawn it,
    /// `false` when one is already running.
    #[must_use]
    pub fn claim_ticker(&self, room: &str) -> bool {
        self.tickers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(room.to_owned())
    }

    /// Release the per-room ticker claim so the next join spawns a fresh one.
    pub fn release_ticker(&self, room: &str) {
        self.tickers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn join_leave_and_ticker_guard() {
        let registry = RoomRegistry::default();
        let a = registry.alloc_socket();
        let b = registry.alloc_socket();
        assert_ne!(a, b);

        registry.join("room-1", a).await;
        registry.join("room-1", b).await;
        assert_eq!(registry.member_count("room-1").await, 2);
        assert!(!registry.is_empty("room-1").await);

        registry.leave_all(a).await;
        assert_eq!(registry.member_count("room-1").await, 1);

        let mut live = registry.live_rooms().await;
        assert_eq!(live, ["room-1".to_owned()].into_iter().collect());
        registry.leave_all(b).await;
        assert!(registry.is_empty("room-1").await);
        live = registry.live_rooms().await;
        assert!(live.is_empty(), "empty rooms are not live");

        assert!(registry.claim_ticker("room-1"));
        assert!(!registry.claim_ticker("room-1"));
        registry.release_ticker("room-1");
        assert!(registry.claim_ticker("room-1"));

        registry.leave_all(b).await;
        assert!(registry.is_empty("room-1").await);
        assert!(registry.is_empty("room-unknown").await);
    }

    /// Leaving one room keeps the socket in the others; the last member
    /// out drops the room entry (SYNC-161 slug upgrade moves one socket).
    #[tokio::test]
    async fn leave_one_room_keeps_other_memberships() {
        let registry = RoomRegistry::default();
        let a = registry.alloc_socket();
        let b = registry.alloc_socket();
        registry.join("old-room", a).await;
        registry.join("old-room", b).await;
        registry.join("other-room", a).await;

        registry.leave("old-room", a).await;
        assert_eq!(registry.member_count("old-room").await, 1);
        assert_eq!(registry.member_count("other-room").await, 1);

        registry.leave("old-room", b).await;
        assert!(registry.is_empty("old-room").await);
        assert_eq!(registry.member_count("other-room").await, 1);
    }
}
