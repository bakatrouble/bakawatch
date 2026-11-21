//! WebSocket transport for `GET /api/ws` (SYNC-207 step 6: `bakasync-ws`).
//!
//! The socket transport — upgrade route, per-socket loop, room registry,
//! Valkey-backed [`RoomBackend`], and the typed wire schema — lives in the
//! `bakasync-ws` crate. This module re-exports it so the existing
//! `crate::api::ws::*` paths (REST handlers, `main.rs`, and the integration
//! tests) keep working unchanged.
//!
//! The engine reads a ws-owned [`WsConfig`], never the serve config: the
//! API crate fills it from [`ServeConfig`](crate::config::ServeConfig) with
//! [`ws_config_from_serve`] (moved to `bakasync-api` in SYNC-208 step 7
//! with the config layer).

pub use bakasync_api::ws_config::ws_config_from_serve;
pub use bakasync_ws::WsConfig;
pub use bakasync_ws::ws::*;
