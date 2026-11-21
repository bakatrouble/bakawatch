//! WebSocket transport for `GET /api/ws` (PLAN §2.2, T08–T09).
//!
//! This module owns the upgrade route, the per-socket loop (ping/pong
//! heartbeat with `session:clock`, outbound queue cap, `requestId` dedupe,
//! drain-aware close), the room registry, and the in-process fan-out
//! primitive (`tokio::sync::broadcast` wrapper).
//!
//! Room join and message dispatch are wired in [`inbound`]: inbound frames
//! arrive as the flat envelope shape `{type, requestId?, sourceUserId?,
//! …fields inline}` (PLAN §2.3) and are routed through the dispatch
//! [`Router`](crate::realtime::dispatch::router::Router). Room-scoped S2C
//! events travel on the fan-out with the room id attached; each socket
//! forwards only its own rooms' events.

mod backend;
mod heartbeat;
mod inbound;
mod queue;
mod room_cache;
mod rooms;
pub mod schema;
pub(crate) mod security;
pub(crate) mod signal;
pub(crate) mod slug_rename;
mod ticker;
mod transport;

#[cfg(test)]
mod participant_role_tests;

#[cfg(test)]
mod presence_media_tests;

pub use backend::RoomBackend;
pub use heartbeat::{HeartbeatConfig, PING_INTERVAL, PONG_TIMEOUT, clock_message, now_ms};
pub(crate) use inbound::handle_binary_chunk;
pub use inbound::{InboundEnvelope, MaybeSession, SocketState, dispatch_inbound_envelope};
pub use queue::{OUTBOUND_QUEUE_CAP, RECENT_REQUEST_IDS_CAP, RequestIdDedupe};
pub use room_cache::RoomCache;
pub use rooms::{RoomRegistry, SocketId};
pub use signal::{
    SDP_MAX_LEN, SIGNAL_MESSAGE_TYPE, SIGNAL_MESSAGE_TYPE_LEGACY, TARGET_NOT_IN_ROOM_CODE,
    handle_webrtc_signal, signal_event, target_in_room,
};
pub use transport::{
    CLOSE_DRAINING, CLOSE_HANDSHAKE_TIMEOUT, CLOSE_PONG_TIMEOUT, CLOSE_QUEUE_FULL, SocketConfig,
    handle_socket, ws_handler,
};

use std::sync::Arc;

use axum::{Router, routing::get};
use tokio::sync::{broadcast, watch};
use tower_sessions::Session;

use transport::ws_handler as upgrade_handler;

use crate::config::ServeConfig;
use crate::media::local::relay::{PendingChunks, ProviderTable};
use crate::realtime::dispatch::router::Router as DispatchRouter;
use crate::storage::valkey::Store;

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
    pub fn new(capacity: usize) -> Self {
        Self {
            tx: broadcast::channel(capacity.max(1)).0,
        }
    }

    /// Publish an event. Returns the number of live receivers.
    /// Messages are never blocked on: with no receivers the event is dropped.
    pub fn publish(&self, event: FanoutEvent) -> usize {
        self.tx.send(event).unwrap_or(0)
    }

    /// Subscribe a socket to server-to-client events.
    pub fn subscribe(&self) -> broadcast::Receiver<FanoutEvent> {
        self.tx.subscribe()
    }

    /// Number of live subscribers. Tests use this to wait until a socket
    /// has subscribed before publishing, so no event is dropped by a
    /// publish-before-subscribe race.
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

/// Shared WebSocket state: fan-out plus the drain signal.
///
/// Cloned into every socket task. `drain()` flips the shared shutdown flag;
/// every socket observes it and closes with a close frame. `/api/ready` (a
/// later task) can read the same flag through [`WsState::is_draining`].
///
/// Room joins run through [`RoomBackend`]: Valkey in production, in-memory
/// for tests. The logged-in account (when the session layer is mounted) is
/// resolved per `room:join` through `auth::caller`.
#[derive(Clone, Debug)]
pub struct WsState {
    fanout: Fanout,
    shutdown_tx: watch::Sender<bool>,
    socket_config: SocketConfig,
    backend: RoomBackend,
    serve: ServeConfig,
    registry: RoomRegistry,
    room_cache: RoomCache,
    router: Arc<DispatchRouter>,
    pending: PendingChunks,
    providers: ProviderTable,
    /// SQL room registry for creation/deletion dual-writes (SYNC-164).
    /// Shared across clones; set once in `main` after the metadata
    /// database connects, empty in tests. Creation registers it, deletion
    /// removes from it.
    meta: std::sync::Arc<std::sync::OnceLock<crate::storage::sql::SqlStore>>,
}

/// Minimal serve config for tests: anonymous creation allowed, Valkey URL
/// present so validation would pass. Production always overrides this with
/// the real config via [`WsState::with_serve_config`].
fn default_serve_config() -> ServeConfig {
    use clap::Parser as _;
    crate::config::Cli::try_parse_from(["bakasync", "--valkey-url", "redis://127.0.0.1:6379"])
        .expect("default serve config parses")
        .serve
}

impl WsState {
    /// Default state: 1024-event fan-out, default socket config, in-memory
    /// room backend (tests override with [`WsState::with_backend`]).
    pub fn new() -> Self {
        Self {
            fanout: Fanout::new(FANOUT_CAPACITY),
            shutdown_tx: watch::channel(false).0,
            socket_config: SocketConfig::default(),
            backend: RoomBackend::fake(),
            serve: default_serve_config(),
            registry: RoomRegistry::default(),
            room_cache: RoomCache::default(),
            router: Arc::new(DispatchRouter::new()),
            pending: PendingChunks::default(),
            providers: ProviderTable::default(),
            meta: std::sync::Arc::new(std::sync::OnceLock::new()),
        }
    }

    /// Share the SQL registry with all clones (called once in `main`).
    pub fn set_meta(&self, meta: crate::storage::sql::SqlStore) {
        let _ = self.meta.set(meta);
    }

    /// The SQL registry, once `main` has connected it (`None` in tests).
    pub fn meta(&self) -> Option<&crate::storage::sql::SqlStore> {
        self.meta.get()
    }

    /// Override the per-socket config (heartbeat intervals, caps).
    /// Tests use this to run the heartbeat fast.
    pub fn with_socket_config(mut self, config: SocketConfig) -> Self {
        self.socket_config = config;
        self
    }

    /// Override the fan-out capacity (used by the queue-cap flood test).
    pub fn with_fanout_capacity(mut self, capacity: usize) -> Self {
        self.fanout = Fanout::new(capacity);
        self
    }

    /// Override the room backend (production wires Valkey here).
    pub fn with_backend(mut self, backend: RoomBackend) -> Self {
        self.backend = backend;
        self
    }

    /// Override the serve config (production wires the real config here).
    pub fn with_serve_config(mut self, serve: ServeConfig) -> Self {
        self.serve = serve;
        self
    }

    /// Per-socket config applied to new connections.
    pub fn socket_config(&self) -> &SocketConfig {
        &self.socket_config
    }

    /// The in-process fan-out channel.
    pub fn fanout(&self) -> &Fanout {
        &self.fanout
    }

    /// Where room joins read and write.
    pub fn backend(&self) -> &RoomBackend {
        &self.backend
    }

    /// Serve config (creation rules) for the join flow.
    pub fn serve_config(&self) -> &ServeConfig {
        &self.serve
    }

    /// Room membership registry.
    pub fn registry(&self) -> &RoomRegistry {
        &self.registry
    }

    /// Per-room state cache fed by pub/sub (SYNC-112).
    pub fn room_cache(&self) -> &RoomCache {
        &self.room_cache
    }

    /// The dispatch router (message type → handler, WS buckets).
    pub fn router(&self) -> &DispatchRouter {
        &self.router
    }

    /// In-flight local-file provider reads (L01), completed by
    /// `local-media:chunk` on the owner's socket.
    pub fn pending_chunks(&self) -> &PendingChunks {
        &self.pending
    }

    /// Local-file provider presence (L01): which owner sockets serve which
    /// media id. Zero sockets means zero presence.
    pub fn providers(&self) -> &ProviderTable {
        &self.providers
    }

    /// The Valkey store, when the backend has one.
    pub fn store(&self) -> Option<&Store> {
        self.backend.store()
    }

    /// The session's account [`Caller`](crate::realtime::admission::Caller), or `None` when anonymous.
    pub async fn account_caller(
        &self,
        session: &Option<Session>,
    ) -> Option<crate::realtime::admission::Caller> {
        self.account_profile(session)
            .await
            .as_ref()
            .map(crate::auth::caller::account_caller)
    }

    /// The session's account row, or `None` for anonymous sockets. Used to
    /// resolve the presence display name (display name, else username).
    pub async fn account_profile(
        &self,
        session: &Option<Session>,
    ) -> Option<crate::auth::accounts::StoredAccount> {
        if let (Some(session), Some(meta)) = (session.as_ref(), self.meta()) {
            return crate::auth::caller::session_account(meta, session)
                .await
                .unwrap_or(None);
        }
        let (Some(session), Some(store)) = (session.as_ref(), self.store()) else {
            return None;
        };
        crate::auth::caller::session_account(store, session)
            .await
            .unwrap_or(None)
    }

    /// Subscribe to server-to-client events.
    pub fn subscribe(&self) -> broadcast::Receiver<FanoutEvent> {
        self.fanout.subscribe()
    }

    /// Number of live fan-out subscribers (test synchronization).
    pub fn receiver_count(&self) -> usize {
        self.fanout.receiver_count()
    }

    /// Watcher for the shared shutdown signal.
    pub fn shutdown_watcher(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// Mark the server draining: every socket closes with a close frame,
    /// and new upgrades are rejected with 503.
    pub fn drain(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// SYNC-160 leave path: stamp the empty age on every room in
    /// `sock_rooms` that has no members left (the caller already removed
    /// the socket from the registry). Rooms with members left are untouched;
    /// joins clear the stamp through `add_participant`.
    pub async fn note_rooms_quiet(&self, sock_rooms: &std::collections::HashSet<String>) {
        let now = crate::realtime::state::now_ms();
        for room in sock_rooms {
            if self.registry.is_empty(room).await {
                self.backend.note_room_quiet(room, now).await;
            }
        }
    }
    /// Drain flag, readable by `/api/ready` later.
    pub fn is_draining(&self) -> bool {
        *self.shutdown_tx.borrow()
    }
}

impl Default for WsState {
    fn default() -> Self {
        Self::new()
    }
}

/// Router serving `GET /api/ws`. Merge with the other routers.
pub fn router(state: WsState) -> Router {
    Router::new()
        .route("/api/ws", get(upgrade_handler))
        .with_state(state)
}
