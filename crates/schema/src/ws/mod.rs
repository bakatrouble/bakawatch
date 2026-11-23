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

pub mod client;
pub mod envelope;
pub mod server;

pub use client::media::{
    AbrPublishMessage, LocalMediaChunkMessage, LocalMediaReadyMessage, ViewerRemintMessage,
};
pub use client::message::ClientMessage;
pub use client::message_kind::MessageKind;
pub use client::playlist_ingest::PlaylistPreviewMessage;
pub use client::signal::{LocalMediaSignalMessage, SignalBody, SignalType};
pub use envelope::Envelope;
pub use server::media::{
    LocalMediaReadMessage, LocalMediaReadyReplyMessage, LocalMediaSignalReceiveMessage,
};
pub use server::message::ServerMessage;

// The `/api/ws` channel for the AsyncAPI document. oas-forge reads the doc
// blocks below (`build.rs` regenerates the document on every build); nothing
// here runs.

/// @asyncapi
/// asyncapi: 3.1.0
/// info: { title: bakawatch WebSocket API, version: "{{CARGO_PKG_VERSION}}", description: "The room WebSocket: one socket per room page, all messages in both directions." }
/// servers:
///   homelab: { host: 127.0.0.1:3000, protocol: ws, description: "Single-node homelab deploy. Use wss behind TLS." }
#[allow(dead_code)]
fn asyncapi_root() {}

/// @channel /api/ws
/// Broadcast your presence state to the room.
/// Heartbeat carry: time, paused, loading — staleness dims the viewer entry.
/// @tag presence
/// @send ParticipantUpdate: $ParticipantUpdateMessage
/// @openapi message ParticipantUpdate
/// name: participant:update
#[allow(dead_code)]
fn send_participant_update() {}
