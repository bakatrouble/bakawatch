//! Shared schema: every message and DTO shape the server and clients share.
//!
//! * [`ws`]: the WebSocket messages (client envelopes and commands, server
//!   snapshots and notices).
//! * [`http`]: the HTTP request and response DTOs.
//! * The playlist and room wire types, the ABR rendition, the playback mode,
//!   and the in-process fan-out channel at the crate root.
//!
//! Pure serde types with no transport.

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
pub mod http;
pub mod import_views;
pub mod join_msg;
pub mod notices;
pub mod playback_mode;
pub mod playback_msg;
pub mod playlist_msg;
pub mod presence_msg;
pub mod snapshot;
pub mod ws;
