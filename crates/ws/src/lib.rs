//! WebSocket transport: the upgrade route, the per-socket loop (heartbeat,
//! outbound queue, `requestId` dedupe, drain-aware close). The message shapes
//! live in `bakawatch-schema::ws`; the engine (room backend, registry, cache,
//! ticker) lives in `bakawatch-realtime::hub`.
//!
//! * WS rate limiting lives in `bakawatch-ratelimit` (`room` module).
//! * The per-inbound-message span helper lives in `bakawatch-telemetry`.
//! * Session to account resolution lives in `bakawatch-auth` (`session_accounts`);
//!   the binary injects it into [`WsState`].

mod heartbeat;
mod inbound;
mod queue;
pub(crate) mod signal;
mod transport;

#[cfg(test)]
mod default_config_tests;
#[cfg(test)]
mod presence_media_tests;

pub use heartbeat::{HeartbeatConfig, PING_INTERVAL, PONG_TIMEOUT, clock_message, now_ms};
pub(crate) use inbound::handle_binary_chunk;
pub use inbound::{MaybeSession, SocketState, dispatch_inbound_envelope};
pub use queue::{OUTBOUND_QUEUE_CAP, RECENT_REQUEST_IDS_CAP, RequestIdDedupe};
pub use signal::{
    SDP_MAX_LEN, SIGNAL_MESSAGE_TYPE, TARGET_NOT_IN_ROOM_CODE, handle_webrtc_signal, signal_event,
    target_in_room,
};
pub use transport::{
    CLOSE_DRAINING, CLOSE_HANDSHAKE_TIMEOUT, CLOSE_PONG_TIMEOUT, CLOSE_QUEUE_FULL, SocketConfig,
    handle_socket, ws_handler,
};

use axum::{Router, routing::get};

use tower_sessions::Session;

use transport::ws_handler as upgrade_handler;

use std::ops::Deref;
use std::sync::Arc;

use bakawatch_auth::session_accounts::{AccountResolver, AccountSession};
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::shared::FanoutEvent;

/// Shared WebSocket state: the engine hub plus the transport's own config
/// and drain signal.
///
/// Cloned into every socket task. `drain()` flips the shared shutdown flag;
/// every socket observes it and closes with a close frame. The engine is
/// reached through `Deref` to [`RoomHub`].
#[derive(Clone, Debug)]
pub struct WsState {
    hub: RoomHub,
    socket_config: SocketConfig,
    accounts: Option<Arc<dyn AccountResolver>>,
}

impl Deref for WsState {
    type Target = RoomHub;

    fn deref(&self) -> &RoomHub {
        &self.hub
    }
}

impl WsState {
    /// State over an engine hub (built over the connected store) and the
    /// default socket config.
    #[must_use]
    pub fn new(hub: RoomHub) -> Self {
        Self {
            hub,
            socket_config: SocketConfig::default(),
            accounts: None,
        }
    }

    /// The engine hub this transport reads and writes.
    #[must_use]
    pub fn hub(&self) -> &RoomHub {
        &self.hub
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
    pub fn with_fanout_capacity(self, capacity: usize) -> Self {
        Self {
            hub: self.hub.with_fanout_capacity(capacity),
            ..self
        }
    }

    /// Override the serve config (production wires the real config here).
    #[must_use]
    pub fn with_serve_config(self, serve: WsConfig) -> Self {
        Self {
            hub: self.hub.with_serve_config(serve),
            ..self
        }
    }

    /// Per-socket config applied to new connections.
    #[must_use]
    pub fn socket_config(&self) -> &SocketConfig {
        &self.socket_config
    }

    /// Install the session-to-account resolver (the api layer does this).
    #[must_use]
    pub fn with_account_resolver(mut self, resolver: Arc<dyn AccountResolver>) -> Self {
        self.accounts = Some(resolver);
        self
    }

    /// The account the session resolves to right now, or `None` when the
    /// socket is anonymous, the session is unknown, or no resolver is set.
    /// Resolved on every call, so a logout or a disabled account takes
    /// effect at the next `room:join`.
    pub async fn account_session(&self, session: Option<&Session>) -> Option<AccountSession> {
        let (Some(session), Some(resolver)) = (session, self.accounts.as_ref()) else {
            return None;
        };
        resolver.resolve(session).await
    }
}

/// Router serving `GET /api/ws`. Merge with the other routers.
pub fn router(state: WsState) -> Router {
    Router::new()
        .route("/api/ws", get(upgrade_handler))
        .with_state(state)
}
