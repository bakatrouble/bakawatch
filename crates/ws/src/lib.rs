//! WebSocket transport: the upgrade route, the per-socket loop (heartbeat,
//! outbound queue, `requestId` dedupe, drain-aware close), and the typed wire
//! schema (C2S/S2C). The engine (room backend, registry, cache, ticker) lives
//! in `bakasync-realtime::hub`.
//!
//! * WS rate limiting lives in `bakasync-ratelimit` (`room` module).
//! * The per-inbound-message span helper lives in `bakasync-telemetry`.
//! * Session to account resolution is injected by the api layer through
//!   [`AccountResolver`].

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

mod heartbeat;
mod inbound;
mod queue;
pub mod schema;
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
pub use schema::{ClientMessage, Envelope};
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

use futures_util::future::BoxFuture;

use bakasync_realtime::config::WsConfig;
use bakasync_realtime::hub::RoomHub;
use bakasync_wire::fanout::FanoutEvent;

/// The account a session resolves to, as a socket uses it.
#[derive(Clone, Debug)]
pub struct AccountSession {
    /// The caller for rights checks.
    pub caller: bakasync_domain::caller::Caller,
    /// Presence name: the display name when set, else the username.
    pub presence_name: String,
}

/// Resolves a session to its live account. Implemented by the api layer,
/// which owns sessions and accounts; the socket only asks.
pub trait AccountResolver: std::fmt::Debug + Send + Sync {
    /// The account for `session`, or `None` when it is anonymous, unknown,
    /// or disabled.
    fn resolve<'a>(&'a self, session: &'a Session) -> BoxFuture<'a, Option<AccountSession>>;
}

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
    /// Default state: the default engine hub and socket config.
    #[must_use]
    pub fn new() -> Self {
        Self {
            hub: RoomHub::new(),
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

    /// Override the room backend (production wires Valkey here).
    #[must_use]
    pub fn with_backend(self, backend: bakasync_realtime::hub::backend::RoomBackend) -> Self {
        Self {
            hub: self.hub.with_backend(backend),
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
