//! Typed C2S playback command decode (`PLAN.md` §2.3, T11).
//!
//! Thin re-export of [`bakasync_domain::playback_msg`] (SYNC-204 step 3).
//! [`decode_command`] validates the flat envelope through the message
//! structs (shape via serde, ranges below); [`apply_command`] in
//! [`super::playback`] mutates. `Err` means nack `invalid_payload`.
//! The typed-message conversion (`command_from_message(&ClientMessage)`)
//! lives in `api::ws::schema::c2s_playback` — it needs the `ClientMessage`
//! union, which stays in the monolith.

pub use bakasync_domain::playback_msg::{PlaybackCommand, decode_command};
