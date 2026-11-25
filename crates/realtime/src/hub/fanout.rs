//! In-process fan-out for S2C events.
//!
//! A thin wrapper around a `tokio::sync::broadcast` channel. Valkey pub/sub
//! is explicitly not used; fan-out stays in-process. The event type is
//! [`FanoutEvent`] in `bakawatch-schema`.

use tokio::sync::broadcast;

use bakawatch_schema::shared::FanoutEvent;

/// Capacity of the in-process fan-out broadcast channel.
pub const FANOUT_CAPACITY: usize = 1024;

/// In-process fan-out: a thin wrapper around a `broadcast` sender.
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
    #[allow(
        clippy::must_use_candidate,
        reason = "broadcast is fire-and-forget; the receiver count is informational."
    )]
    pub fn publish(&self, event: FanoutEvent) -> usize {
        self.tx.send(event).unwrap_or(0)
    }

    /// The sender half, for code that only publishes (the local-file serve).
    #[must_use]
    pub fn sender(&self) -> broadcast::Sender<FanoutEvent> {
        self.tx.clone()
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
