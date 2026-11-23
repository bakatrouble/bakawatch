//! Shared schema: every message and DTO shape the server and clients share.
//!
//! * [`ws`]: the WebSocket protocol: client envelopes and commands, and the
//!   server envelope.
//! * [`shared`]: payloads both the WebSocket and HTTP layers use (snapshots,
//!   notices, playlist and playback messages, the ABR rendition, the playback
//!   mode, and the in-process fan-out channel).
//! * [`room`]: the room record and its value types (roles, playlist, playback,
//!   participants, presence, the action log, the join-password record).
//! * [`http`]: the HTTP request and response DTOs.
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

pub mod http;
pub mod room;
pub mod shared;
pub mod ws;
