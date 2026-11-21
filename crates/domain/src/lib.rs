//! bakasync domain layer: pure room state, playlist/playback models, and
//! admission helpers with no I/O.
//!
//! Everything here is pure types and functions over [`state::RoomState`]:
//! no storage, media, WS transport, API, telemetry, config, or CLI
//! dependency. The monolith (`bakasync`) re-exports these items from their
//! original `bakasync::realtime::*` paths, so callers and tests do not change.
//!
//! Modules that still need I/O or wire-schema types (playback commands over
//! `ServerMessage`, presence `apply_*` over C2S messages, slug claims over
//! Valkey, the role gate over `SessionKind`) stay in the monolith; see the
//! step-1 report for the per-module reason.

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

pub mod accounts;
pub mod actionlog;
pub mod identities;
pub mod ownership;
pub mod presence;
pub mod room_display_name;
pub mod room_security;
pub mod sessions;
pub mod slugs;
pub mod state;
