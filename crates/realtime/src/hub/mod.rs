//! The room hub: the engine state every socket task reads through.
//!
//! [`RoomHub`] owns the fan-out channel, the room backend (Valkey or the
//! in-memory fake), the socket registry, the room-state cache, the dispatch
//! router, and local-file provider state. The WebSocket transport in
//! `bakasync-ws` wraps it and adds only per-socket config and the drain flag.

pub mod abr;
pub mod backend;
pub mod changes;
pub mod local_media;
pub mod playlist;
pub mod preview;
pub mod room_cache;
pub mod rooms;
pub mod ticker;

use std::sync::{Arc, OnceLock};

use tokio::sync::{broadcast, watch};

use bakasync_media::local::relay::{PendingChunks, ProviderTable};
use bakasync_store::sql::SqlStore;
use bakasync_store::valkey::Store;
use bakasync_wire::fanout::{FANOUT_CAPACITY, Fanout, FanoutEvent};

use crate::config::WsConfig;
use crate::dispatch::router::Router as DispatchRouter;

use backend::RoomBackend;
use room_cache::RoomCache;
use rooms::RoomRegistry;

/// Test default: [`WsConfig::test_config`] (anonymous creation allowed,
/// Valkey URL present so validation would pass). Production always
/// overrides this via [`RoomHub::with_serve_config`].
fn default_serve_config() -> WsConfig {
    WsConfig::test_config()
}

/// Shared engine state for every socket, cloned into each socket task.
#[derive(Clone, Debug)]
pub struct RoomHub {
    fanout: Fanout,
    backend: RoomBackend,
    serve: WsConfig,
    registry: RoomRegistry,
    room_cache: RoomCache,
    router: Arc<DispatchRouter>,
    pending: PendingChunks,
    providers: ProviderTable,
    /// Server-wide drain flag: every socket closes once it is set.
    shutdown_tx: watch::Sender<bool>,
    /// SQL room registry for creation/deletion dual-writes.
    /// Shared across clones; set once in `main` after the metadata
    /// database connects, empty in tests. Creation registers it, deletion
    /// removes from it.
    meta: Arc<OnceLock<SqlStore>>,
}

impl RoomHub {
    /// Default hub: 1024-event fan-out, the room backend (in-memory
    /// [`RoomBackend::fake`] when the `test-helpers` feature is compiled in,
    /// fail-closed [`RoomBackend::disabled`] otherwise), and test config.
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
            backend,
            serve: default_serve_config(),
            registry: RoomRegistry::default(),
            room_cache: RoomCache::default(),
            router: Arc::new(DispatchRouter::new()),
            pending: PendingChunks::default(),
            providers: ProviderTable::default(),
            shutdown_tx: watch::channel(false).0,
            meta: Arc::new(OnceLock::new()),
        }
    }

    /// Share the SQL registry with all clones (called once in `main`).
    pub fn set_meta(&self, meta: SqlStore) {
        let _ = self.meta.set(meta);
    }

    /// The SQL registry, once `main` has connected it (`None` in tests).
    #[must_use]
    pub fn meta(&self) -> Option<&SqlStore> {
        self.meta.get()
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

    /// Drain flag, readable by `/api/ready` later.
    #[must_use]
    pub fn is_draining(&self) -> bool {
        *self.shutdown_tx.borrow()
    }

    /// Leave path: stamp the empty age on every room in `sock_rooms` that
    /// has no members left (the caller already removed the socket from the
    /// registry). Rooms with members left are untouched; joins clear the
    /// stamp through `add_participant`.
    pub async fn note_rooms_quiet(&self, sock_rooms: &std::collections::HashSet<String>) {
        let now = bakasync_domain::state::now_ms();
        for room in sock_rooms {
            if self.registry.is_empty(room).await {
                self.backend.note_room_quiet(room, now).await;
            }
        }
    }
}

impl Default for RoomHub {
    fn default() -> Self {
        Self::new()
    }
}
