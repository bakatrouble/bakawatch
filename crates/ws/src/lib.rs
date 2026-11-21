//! WebSocket engine: room realtime plus the socket transport (SYNC-207).
//!
//! Split out of the `bakasync` monolith (step 6): everything here depends on
//! [`bakasync_domain`], [`bakasync_store`], and [`bakasync_media`] only,
//! never on the monolith. The monolith (`bakasync`) re-exports these items
//! from their original `bakasync::realtime::*` and `bakasync::api::ws::*`
//! paths, so the REST handlers, `main.rs`, and the integration tests keep
//! working unchanged.
//!
//! * [`realtime`]: the room engine — admission, slugs, identity, state,
//!   dispatch (router + join flows), presence, playback and playlist
//!   mutations, deletion, sweep, and the background jobs (duration,
//!   thumbnail, live resolve, stale-refresh, reclaim).
//! * [`ws`]: the socket transport — upgrade route, per-socket loop
//!   (heartbeat, outbound queue, `requestId` dedupe, drain-aware close),
//!   the room registry, the Valkey-backed [`ws::RoomBackend`], and the
//!   typed wire schema (C2S/S2C).
//! * [`config`]: the ws-owned [`WsConfig`] the monolith fills from
//!   `WsConfig` (the crate never imports the config layer).
//! * [`ratelimit`]: the WS-only per-`(room, user)` GCRA buckets
//!   ([`ratelimit::WsMessageKind`], [`ratelimit::WsRateLimits`]) plus the
//!   [`ratelimit::RoomUser`] key. The generic governor/HTTP machinery stays
//!   in the monolith; the router's bucket behaviour is unchanged.
//! * `telemetry`: [`bakasync_domain::redact`] (single copy, re-exported)
//!   plus the pure [`telemetry::ws_message_span`] helper, moved here with
//!   the only callers (the transport).
//! * [`auth`]: the session → [`realtime::admission::Caller`] mapping the
//!   engine needs ([`auth::account_caller`], [`auth::session_account`],
//!   [`auth::presence_name`]) plus the argon2id account-password wrappers.
//!   Backed by [`bakasync_store::AccountRepo`] and `tower-sessions` only;
//!   the session-cookie layer and the HTTP auth routes stay in the monolith.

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

pub mod auth;
pub mod config;
pub mod ratelimit;
pub mod realtime;
pub mod telemetry;
pub mod ws;

pub use config::WsConfig;
