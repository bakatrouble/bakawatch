//! bakasync domain layer: room and playback vocabulary with its pure rules.
//! No I/O.
//!
//! Sits below `bakasync-store` and `bakasync-schema`, which is why it cannot
//! move into `bakasync-realtime`. The SSRF guard lives in `bakasync-media`,
//! the proxy tokens in `bakasync-store`.
//!
//! Everything here is pure types and functions: no storage, Valkey, reqwest,
//! yt-dlp, ffmpeg, WS transport, telemetry, config, or CLI dependency. I/O
//! lives in the owner crates: the Valkey/SQL store, the media pipeline, the
//! engine, the transports, and the binary.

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

pub mod actionlog;
pub mod caller;
pub mod ownership;
pub mod presence;
pub mod room_display_name;
pub mod room_security;
pub mod slugs;
pub mod state;
pub mod state_split;
