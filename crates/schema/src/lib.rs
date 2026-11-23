//! Shared schema: the WebSocket message shapes (client envelopes and
//! commands, server snapshots and notices) and the in-process fan-out. Pure
//! serde types with no transport.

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

pub mod abr;
pub mod envelope;
pub mod fanout;
pub mod import_views;
pub mod join_msg;
pub mod notices;
pub mod playback_msg;
pub mod playlist_msg;
pub mod presence_msg;
pub mod snapshot;
pub mod ws;
