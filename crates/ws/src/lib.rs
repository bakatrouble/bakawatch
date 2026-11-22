//! WebSocket transport: the upgrade route, the per-socket loop (heartbeat,
//! outbound queue, `requestId` dedupe, drain-aware close), the room registry,
//! the Valkey-backed `RoomBackend`, and the typed wire schema (C2S/S2C).
//! The room engine lives in `bakasync-realtime`.
//!
//! * WS rate limiting lives in `bakasync-ratelimit` (`room` module).
//! * The per-inbound-message span helper lives in `bakasync-telemetry`.
//! * Session to caller resolution lives in `bakasync-auth`.

// See the crate `Cargo.toml [lints]`: test code may unwrap/expect freely,
// while production builds warn on panicking helpers.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::todo,
        clippy::unimplemented
    )
)]

mod backend;
mod fanout;
mod heartbeat;
mod inbound;
mod queue;
mod room_cache;
mod rooms;
pub mod schema;
pub(crate) mod signal;
mod ticker;
mod transport;

#[cfg(test)]
mod default_config_tests;
#[cfg(test)]
mod presence_media_tests;

pub use backend::RoomBackend;
pub use heartbeat::{HeartbeatConfig, PING_INTERVAL, PONG_TIMEOUT, clock_message, now_ms};
pub(crate) use inbound::handle_binary_chunk;
pub use inbound::{MaybeSession, SocketState, dispatch_inbound_envelope};
pub use queue::{OUTBOUND_QUEUE_CAP, RECENT_REQUEST_IDS_CAP, RequestIdDedupe};
pub use room_cache::RoomCache;
pub use rooms::{RoomRegistry, SocketId};
pub use schema::{ClientMessage, Envelope};
pub use signal::{
    SDP_MAX_LEN, SIGNAL_MESSAGE_TYPE, TARGET_NOT_IN_ROOM_CODE, handle_webrtc_signal, signal_event,
    target_in_room,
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

use bakasync_media::local::relay::{PendingChunks, ProviderTable};
use bakasync_realtime::config::WsConfig;
use bakasync_realtime::dispatch::router::Router as DispatchRouter;
use bakasync_store::valkey::Store;

pub use fanout::{FANOUT_CAPACITY, Fanout, FanoutEvent};

/// Shared WebSocket state: fan-out plus the drain signal.
///
/// Cloned into every socket task. `drain()` flips the shared shutdown flag;
/// every socket observes it and closes with a close frame. `/api/ready` (a
/// later task) can read the same flag through [`WsState::is_draining`].
///
/// Room joins run through [`RoomBackend`]: Valkey in production, in-memory
/// for tests. The logged-in account (when the session layer is mounted) is
/// resolved per `room:join` through `bakasync_auth::caller`.
#[derive(Clone, Debug)]
pub struct WsState {
    fanout: Fanout,
    shutdown_tx: watch::Sender<bool>,
    socket_config: SocketConfig,
    backend: RoomBackend,
    serve: WsConfig,
    registry: RoomRegistry,
    room_cache: RoomCache,
    router: Arc<DispatchRouter>,
    pending: PendingChunks,
    providers: ProviderTable,
    /// SQL room registry for creation/deletion dual-writes.
    /// Shared across clones; set once in `main` after the metadata
    /// database connects, empty in tests. Creation registers it, deletion
    /// removes from it.
    meta: std::sync::Arc<std::sync::OnceLock<bakasync_store::sql::SqlStore>>,
}

/// Test default: [`WsConfig::test_config`] (anonymous creation allowed,
/// Valkey URL present so validation would pass). Production always
/// overrides this with the real config via [`WsState::with_serve_config`].
fn default_serve_config() -> WsConfig {
    WsConfig::test_config()
}

impl WsState {
    /// Default state: 1024-event fan-out, default socket config, and the
    /// room backend (in-memory [`RoomBackend::fake`] when the `test-helpers`
    /// feature is compiled in, fail-closed
    /// [`RoomBackend::disabled`](RoomBackend::disabled) otherwise; tests
    /// override with [`WsState::with_backend`]).
    #[must_use]
    pub fn new() -> Self {
        // `RoomBackend::fake` is test-only behind `test-helpers`.
        // Production (`main`) always overrides this via `with_backend`.
        #[cfg(any(test, feature = "test-helpers"))]
        let backend = RoomBackend::fake();
        #[cfg(not(any(test, feature = "test-helpers")))]
        let backend = RoomBackend::disabled();
        Self {
            fanout: Fanout::new(FANOUT_CAPACITY),
            shutdown_tx: watch::channel(false).0,
            socket_config: SocketConfig::default(),
            backend,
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
    pub fn set_meta(&self, meta: bakasync_store::sql::SqlStore) {
        let _ = self.meta.set(meta);
    }

    /// The SQL registry, once `main` has connected it (`None` in tests).
    #[must_use]
    pub fn meta(&self) -> Option<&bakasync_store::sql::SqlStore> {
        self.meta.get()
    }

    /// Override the per-socket config (heartbeat intervals, caps).
    /// Tests use this to run the heartbeat fast.
    #[must_use]
    pub fn with_socket_config(mut self, config: SocketConfig) -> Self {
        self.socket_config = config;
        self
    }

    /// Override the fan-out capacity (used by the queue-cap flood test).
    #[must_use]
    pub fn with_fanout_capacity(mut self, capacity: usize) -> Self {
        self.fanout = Fanout::new(capacity);
        self
    }

    /// Override the room backend (production wires Valkey here).
    #[must_use]
    pub fn with_backend(mut self, backend: RoomBackend) -> Self {
        self.backend = backend;
        self
    }

    /// Override the serve config (production wires the real config here).
    #[must_use]
    pub fn with_serve_config(mut self, serve: WsConfig) -> Self {
        self.serve = serve;
        self
    }

    /// Per-socket config applied to new connections.
    #[must_use]
    pub fn socket_config(&self) -> &SocketConfig {
        &self.socket_config
    }

    /// The in-process fan-out channel.
    #[must_use]
    pub fn fanout(&self) -> &Fanout {
        &self.fanout
    }

    /// Where room joins read and write.
    #[must_use]
    pub fn backend(&self) -> &RoomBackend {
        &self.backend
    }

    /// Serve config (creation rules) for the join flow.
    #[must_use]
    pub fn serve_config(&self) -> &WsConfig {
        &self.serve
    }

    /// Room membership registry.
    #[must_use]
    pub fn registry(&self) -> &RoomRegistry {
        &self.registry
    }

    /// Per-room state cache fed by pub/sub.
    #[must_use]
    pub fn room_cache(&self) -> &RoomCache {
        &self.room_cache
    }

    /// The dispatch router (message type → handler, WS buckets).
    #[must_use]
    pub fn router(&self) -> &DispatchRouter {
        &self.router
    }

    /// In-flight local-file provider reads (L01), completed by
    /// `local-media:chunk` on the owner's socket.
    #[must_use]
    pub fn pending_chunks(&self) -> &PendingChunks {
        &self.pending
    }

    /// Local-file provider presence (L01): which owner sockets serve which
    /// media id. Zero sockets means zero presence.
    #[must_use]
    pub fn providers(&self) -> &ProviderTable {
        &self.providers
    }

    /// The Valkey store, when the backend has one.
    #[must_use]
    pub fn store(&self) -> Option<&Store> {
        self.backend.store()
    }

    /// The session's account [`Caller`](bakasync_domain::caller::Caller), or `None` when anonymous.
    pub async fn account_caller(
        &self,
        session: Option<&Session>,
    ) -> Option<bakasync_domain::caller::Caller> {
        self.account_profile(session)
            .await
            .as_ref()
            .map(bakasync_auth::caller::account_caller)
    }

    /// The session's account row, or `None` for anonymous sockets. Used to
    /// resolve the presence display name (display name, else username).
    pub async fn account_profile(
        &self,
        session: Option<&Session>,
    ) -> Option<bakasync_domain::accounts::StoredAccount> {
        if let (Some(session), Some(meta)) = (session, self.meta()) {
            return bakasync_auth::caller::session_account(meta, session)
                .await
                .unwrap_or(None);
        }
        let (Some(session), Some(store)) = (session, self.store()) else {
            return None;
        };
        bakasync_auth::caller::session_account(store, session)
            .await
            .unwrap_or(None)
    }

    /// Subscribe to server-to-client events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<FanoutEvent> {
        self.fanout.subscribe()
    }

    /// Number of live fan-out subscribers (test synchronization).
    #[must_use]
    pub fn receiver_count(&self) -> usize {
        self.fanout.receiver_count()
    }

    /// Watcher for the shared shutdown signal.
    #[must_use]
    pub fn shutdown_watcher(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// Mark the server draining: every socket closes with a close frame,
    /// and new upgrades are rejected with 503.
    pub fn drain(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// Leave path: stamp the empty age on every room in
    /// `sock_rooms` that has no members left (the caller already removed
    /// the socket from the registry). Rooms with members left are untouched;
    /// joins clear the stamp through `add_participant`.
    pub async fn note_rooms_quiet(&self, sock_rooms: &std::collections::HashSet<String>) {
        let now = bakasync_domain::state::now_ms();
        for room in sock_rooms {
            if self.registry.is_empty(room).await {
                self.backend.note_room_quiet(room, now).await;
            }
        }
    }
    /// Drain flag, readable by `/api/ready` later.
    #[must_use]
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
