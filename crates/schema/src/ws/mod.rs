//! Flat WebSocket message schemas for the AsyncAPI document.
//!
//! The wire envelope is flat: `{type, requestId?, sourceUserId?, …fields
//! inline}`. Every struct here models one message exactly that way — the
//! discriminator `type`, the optional envelope meta (`requestId`,
//! `sourceUserId`), and the message fields side by side. S2C events that
//! carry a nested `payload` object model it as an ordinary typed message
//! field.
//!
//! These types run at runtime: emitters serialise them and handlers decode
//! them (`build.rs` reads the doc comments (`@openapi`, `@channel`) and
//! writes `docs/asyncapi/asyncapi.yaml`).
//! Doc comments become schema descriptions, and each message's `type` is
//! pinned to its wire name with a `const`.

pub mod c2s;
pub mod c2s_media;
pub mod c2s_playback;
pub mod c2s_playlist;
pub mod c2s_playlist_cmd;
pub mod c2s_playlist_ingest;
pub mod c2s_room;
pub mod c2s_signal;
pub mod envelope;
pub mod message_kind;
pub mod s2c;
pub mod s2c_envelope;
pub mod s2c_media;
pub mod s2c_notices;

mod channels;
