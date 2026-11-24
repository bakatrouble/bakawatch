//! Room registry: which sockets are in which room (in-process, T09).
//!
//! Fan-out itself stays on the shared broadcast [`Fanout`](crate::hub::fanout::Fanout);
//! every socket filters incoming [`FanoutEvent`](bakawatch_schema::shared::FanoutEvent)s by its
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

/// One room's members: socket id → the user id it joined as, if any.
type Members = HashMap<SocketId, Option<String>>;

/// Room id → member sockets, plus the per-room ticker guard.
#[derive(Clone, Debug, Default)]
pub struct RoomRegistry {
    inner: Arc<RwLock<HashMap<String, Members>>>,
    tickers: Arc<Mutex<HashSet<String>>>,
    next_id: Arc<AtomicU64>,
}

/// A user who lost their last socket in a room: `(room id, user id)`.
pub type Departure = (String, String);

impl RoomRegistry {
    /// Allocate a fresh socket id.
    #[must_use]
    pub fn alloc_socket(&self) -> SocketId {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Record `socket` as a member of `room`, joined as `user_id`.
    pub async fn join(&self, room: &str, socket: SocketId, user_id: Option<&str>) {
        self.inner
            .write()
            .await
            .entry(room.to_owned())
            .or_default()
            .insert(socket, user_id.map(str::to_owned));
    }

    /// Remove `socket` from every room. Called on disconnect; empty rooms
    /// stay (rooms have no TTL) but their ticker exits. Returns the rooms
    /// where the socket's user has no other socket left: those participant
    /// rows are ready to be removed.
    pub async fn leave_all(&self, socket: SocketId) -> Vec<Departure> {
        let mut inner = self.inner.write().await;
        let mut departed = Vec::new();
        inner.retain(|room, members| {
            if let Some(Some(user)) = members.remove(&socket)
                && !members
                    .values()
                    .any(|other| other.as_deref() == Some(user.as_str()))
            {
                departed.push((room.clone(), user));
            }
            !members.is_empty()
        });
        departed
    }

    /// Whether `room` currently has members.
    pub async fn is_empty(&self, room: &str) -> bool {
        self.inner
            .read()
            .await
            .get(room)
            .is_none_or(HashMap::is_empty)
    }

    /// Every room id with at least one member.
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
        self.inner.read().await.get(room).map_or(0, HashMap::len)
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

        registry.join("room-1", a, None).await;
        registry.join("room-1", b, None).await;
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
    /// out drops the room entry.
    #[tokio::test]
    async fn leave_one_room_keeps_other_memberships() {
        let registry = RoomRegistry::default();
        let a = registry.alloc_socket();
        let b = registry.alloc_socket();
        registry.join("old-room", a, None).await;
        registry.join("old-room", b, None).await;
        registry.join("other-room", a, None).await;

        registry.leave("old-room", a).await;
        assert_eq!(registry.member_count("old-room").await, 1);
        assert_eq!(registry.member_count("other-room").await, 1);

        registry.leave("old-room", b).await;
        assert!(registry.is_empty("old-room").await);
        assert_eq!(registry.member_count("other-room").await, 1);
    }

    /// The last socket of a user out reports the user as departed; a second
    /// socket of the same user keeps them in the room; anonymous sockets
    /// never report anyone.
    #[tokio::test]
    async fn leave_all_reports_only_users_without_other_sockets() {
        let registry = RoomRegistry::default();
        let tab_one = registry.alloc_socket();
        let tab_two = registry.alloc_socket();
        let guest = registry.alloc_socket();
        let anon = registry.alloc_socket();
        registry.join("room-1", tab_one, Some("alice")).await;
        registry.join("room-1", tab_two, Some("alice")).await;
        registry.join("room-1", guest, Some("bob")).await;
        registry.join("room-1", anon, None).await;
        registry.join("room-2", guest, Some("bob")).await;

        assert!(
            registry.leave_all(tab_one).await.is_empty(),
            "alice still has tab two"
        );
        assert!(
            registry.leave_all(anon).await.is_empty(),
            "anonymous socket"
        );

        let departed = registry.leave_all(tab_two).await;
        assert_eq!(departed, [("room-1".to_owned(), "alice".to_owned())]);

        let mut departed = registry.leave_all(guest).await;
        departed.sort();
        assert_eq!(
            departed,
            [
                ("room-1".to_owned(), "bob".to_owned()),
                ("room-2".to_owned(), "bob".to_owned()),
            ]
        );
        assert!(registry.live_rooms().await.is_empty());
    }
}
