//! In-process fan-out for S2C events (PLAN §2.2).
//!
//! Moved from `bakasync::api::ws::fanout` (SYNC-204 step 3): a thin wrapper
//! around a `tokio::sync::broadcast` channel. Valkey pub/sub is explicitly
//! not used (PLAN §8); fan-out stays in-process. The monolith re-exports
//! these items from `api::ws::{Fanout, FanoutEvent, FANOUT_CAPACITY}`.

use tokio::sync::broadcast;

/// Capacity of the in-process fan-out broadcast channel.
pub const FANOUT_CAPACITY: usize = 1024;

/// Server-to-client event carried on the in-process fan-out channel.
///
/// `room_id` scopes delivery: the transport forwards an event to a socket
/// only when the socket joined that room. `None` broadcasts to every socket
/// (used by tests and floods; room traffic always sets the room).
/// `target_user_id` narrows delivery further to one user's sockets
/// (L02 P2P signaling): non-target sockets skip the event server-side.
#[derive(Clone, Debug)]
pub struct FanoutEvent {
    /// Target room, or `None` for every socket.
    pub room_id: Option<String>,
    /// Target user, or `None` for every socket in the room.
    pub target_user_id: Option<String>,
    /// The S2C JSON payload.
    pub value: serde_json::Value,
}

impl FanoutEvent {
    /// An event for every socket.
    #[must_use]
    pub fn broadcast(value: serde_json::Value) -> Self {
        Self {
            room_id: None,
            target_user_id: None,
            value,
        }
    }

    /// An event for the members of `room_id` only.
    #[must_use]
    pub fn room(room_id: &str, value: serde_json::Value) -> Self {
        Self {
            room_id: Some(room_id.to_owned()),
            target_user_id: None,
            value,
        }
    }

    /// An event for one user's sockets in `room_id` only (L02 signaling).
    /// Sockets of other users skip it server-side; it never reaches them.
    #[must_use]
    pub fn room_target(room_id: &str, user_id: &str, value: serde_json::Value) -> Self {
        Self {
            room_id: Some(room_id.to_owned()),
            target_user_id: Some(user_id.to_owned()),
            value,
        }
    }

    /// Whether this event reaches a socket that joined `rooms` as `user_id`.
    /// Room events reach members only; targeted events reach the target user
    /// only. The transport filters with this predicate.
    #[must_use]
    pub fn delivers_to(
        &self,
        rooms: &std::collections::HashSet<String>,
        user_id: Option<&str>,
    ) -> bool {
        if self
            .room_id
            .as_ref()
            .is_some_and(|room| !rooms.contains(room))
        {
            return false;
        }
        if self
            .target_user_id
            .as_deref()
            .is_some_and(|target| Some(target) != user_id)
        {
            return false;
        }
        true
    }
}

/// In-process fan-out: a thin wrapper around a `broadcast` sender.
///
/// Valkey pub/sub is explicitly not used (PLAN §8); fan-out stays in-process.
#[derive(Clone, Debug)]
pub struct Fanout {
    tx: broadcast::Sender<FanoutEvent>,
}

impl Fanout {
    /// Create a fan-out channel holding up to `capacity` pending events.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            tx: broadcast::channel(capacity.max(1)).0,
        }
    }

    /// Publish an event. Returns the number of live receivers.
    /// Messages are never blocked on: with no receivers the event is dropped.
    #[allow(clippy::must_use_candidate)] // broadcast is fire-and-forget; the receiver count is informational.
    pub fn publish(&self, event: FanoutEvent) -> usize {
        self.tx.send(event).unwrap_or(0)
    }

    /// Subscribe a socket to server-to-client events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<FanoutEvent> {
        self.tx.subscribe()
    }

    /// Number of live subscribers. Tests use this to wait until a socket
    /// has subscribed before publishing, so no event is dropped by a
    /// publish-before-subscribe race.
    #[must_use]
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }
}
