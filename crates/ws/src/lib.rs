//! WebSocket engine: room realtime plus the socket transport.
//!
//! Everything here depends on [`bakasync_domain`], [`bakasync_store`], and
//! [`bakasync_media`] only.
//!
//! * [`realtime`]: the room engine — admission, slugs, identity, state,
//!   dispatch (router + join flows), presence, playback and playlist
//!   mutations, deletion, sweep, and the background jobs (duration,
//!   thumbnail, live resolve, stale-refresh, reclaim).
//! * [`ws`]: the socket transport — upgrade route, per-socket loop
//!   (heartbeat, outbound queue, `requestId` dedupe, drain-aware close),
//!   the room registry, the Valkey-backed [`ws::RoomBackend`], and the
//!   typed wire schema (C2S/S2C).
//! * [`config`]: the ws-owned [`WsConfig`] filled from the API serve config
//!   (the crate never imports the config layer).
//! * [`ratelimit`]: the WS-only per-`(room, user)` GCRA buckets
//!   ([`ratelimit::WsMessageKind`], [`ratelimit::WsRateLimits`]) plus the
//!   [`ratelimit::RoomUser`] key. The generic governor/HTTP machinery lives
//!   in `bakasync-api`; the router's bucket behaviour is unchanged.
//! * `telemetry`: the per-inbound-message span helper, with its only
//!   callers (the socket transport).
//! * [`auth`]: the session → [`realtime::admission::Caller`] mapping the
//!   engine needs ([`auth::account_caller`], [`auth::session_account`],
//!   [`auth::presence_name`]) plus the argon2id account-password wrappers.
//!   Backed by [`bakasync_store::AccountRepo`] and `tower-sessions` only;
//!   the session-cookie layer and the HTTP auth routes live in
//!   `bakasync-api`.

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
