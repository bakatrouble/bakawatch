//! `GET /api/ws` upgrade handler and the per-socket loop.
//!
//! Each socket runs two tasks: a forwarder (this module) that reads inbound
//! frames, heartbeat ticks, room-scoped fan-out events, and the drain signal,
//! and a writer that owns the sink and drains a bounded mpsc queue into TCP.
//! Producers use `try_send` only, so a slow peer fills the 64-slot queue and
//! is dropped with close code 1013 instead of blocking the server.

mod close;
mod frame;
pub mod heartbeat;
pub mod notices;
pub mod queue;
pub(crate) mod socket;

use axum::{
    extract::{State, ws::WebSocketUpgrade},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::time::Duration;

use super::{MaybeSession, WsState};
use heartbeat::HeartbeatConfig;
use queue::{OUTBOUND_QUEUE_CAP, RECENT_REQUEST_IDS_CAP};

/// Close code when the per-socket outbound queue overflows (try again later).
pub const CLOSE_QUEUE_FULL: u16 = 1013;
/// Close code when the server is draining (service restart).
pub const CLOSE_DRAINING: u16 = 1012;
/// Close code after a pong timeout (endpoint going away).
pub const CLOSE_PONG_TIMEOUT: u16 = 1001;

/// Time spent waiting for the peer's close reply during the closing
/// handshake before dropping the socket anyway.
pub const CLOSE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);

/// Per-socket tuning. Passed by value so tests can shrink the heartbeat.
#[derive(Clone, Debug)]
pub struct SocketConfig {
    /// Ping interval and pong timeout.
    pub heartbeat: HeartbeatConfig,
    /// Outbound queue slots (64).
    pub outbound_cap: usize,
    /// Remembered `requestId`s per socket.
    pub dedupe_cap: usize,
}

impl Default for SocketConfig {
    fn default() -> Self {
        Self {
            heartbeat: HeartbeatConfig::default(),
            outbound_cap: OUTBOUND_QUEUE_CAP,
            dedupe_cap: RECENT_REQUEST_IDS_CAP,
        }
    }
}

/// Upgrade `GET /api/ws`. Rejects with 503 while the server is draining.
///
/// `session` is empty without the session layer (tests, or a server started
/// without Valkey): those sockets join anonymously only.
pub async fn ws_handler(
    State(state): State<WsState>,
    MaybeSession(session): MaybeSession,
    ws: WebSocketUpgrade,
) -> Response {
    if state.is_draining() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    ws.on_upgrade(move |socket| socket::handle_socket(socket, state, session))
}
