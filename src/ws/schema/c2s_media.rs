//! Flat C2S local-media and presence messages.
//!
//! Chunk/ready/ABR-publish need owner or moderator (§2.4).
//! `viewer:remint` rotates the range-route capability. `participant:update`,
//! `seek:preview`, and `viewer:media:preferences` are owner/moderator
//! mutations with live handlers (SYNC-94/95/96); the `seek:preview` and
//! `participant:update` WS buckets from §2.7 still apply. P2P signaling lives
//! in [`super::c2s_signal`].

use serde::{Deserialize, Serialize};

use super::{opt_finite_lenient, opt_opt_string, opt_string_lenient};
use crate::media::local::hls::AbrVariant;

/// Presence heartbeat: per-viewer playback write-back (`paused`, `loading`,
/// `error`, `currentTimeMs`; all optional, provided fields patch).
///
/// Stored on the sender's participant entry and fanned out as
/// `presence:batch` (~2 s cadence, or on change). `currentTimeMs` must be
/// finite and `>= 0`; `error: null`/`""` clears the error.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "participant:update"
pub struct ParticipantUpdateMessage {
    /// Message name, fixed to `participant:update`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Whether the sender's player is paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    /// Whether the sender's player is buffering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loading: Option<bool>,
    /// Sender's playback error; `null`/`""` clears it. Absent means no
    /// change; explicit `null` clears — the nesting tells them apart, like
    /// the old field patch did.
    #[serde(
        default,
        deserialize_with = "opt_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub error: Option<Option<String>>,
    /// Sender's playhead in ms; finite and `>= 0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_time_ms: Option<f64>,
}

/// Live seek indicator while the seek bar is dragged (`targetMs` plus
/// `active`; `active: false` clears the preview).
///
/// Sets `playback.seekPreview` (never moves the anchor) and fans out
/// `room:control`. `targetMs` is required when `active` is true and must be
/// finite in `0..=1 day`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "seek:preview"
pub struct SeekPreviewMessage {
    /// Message name, fixed to `seek:preview`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Probe target in ms. Required when `active` is true; ignored when
    /// `active` is false (any shape reads as absent there, like the old
    /// handler which never validated the clearing path).
    #[serde(
        default,
        deserialize_with = "opt_finite_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub target_ms: Option<f64>,
    /// `true` sets the preview, `false` clears it. Required: a missing or
    /// wrongly typed flag nacks `invalid_payload`.
    pub active: bool,
}

/// Per-viewer per-item media choice (`itemId` plus `streamId` and/or
/// `textTrackId`; `null` clears that key).
///
/// `itemId` must exist in the playlist or the message nacks
/// `invalid_payload`. At most 50 items per viewer (oldest evicted). Stored
/// privately on the sender's entry: success answers nothing and fans out
/// nothing.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "viewer:media:preferences"
pub struct ViewerMediaPreferencesMessage {
    /// Message name, fixed to `viewer:media:preferences`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Playlist item the choice applies to; must exist in the playlist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// Rendition choice; `null` clears it. Absent means no change; explicit
    /// `null` clears — the nesting tells them apart, like the old patch did.
    #[serde(
        default,
        deserialize_with = "opt_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub stream_id: Option<Option<String>>,
    /// Caption-track choice (`null` disables captions explicitly). Absent
    /// means no change; explicit `null` clears.
    #[serde(
        default,
        deserialize_with = "opt_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub text_track_id: Option<Option<String>>,
}

/// Provider answer to a parked `local-media:read` (L01).
///
/// JSON form carries base64 `data` (or `error`); the binary fast path
/// (`u32 BE id-len || requestId || raw bytes`) carries bytes only. Late or
/// unknown `requestId`s are dropped silently. The inline `requestId` doubles
/// as the envelope dedupe id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:chunk"
pub struct LocalMediaChunkMessage {
    /// Message name, fixed to `local-media:chunk`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Parked read this answers; doubles as the `requestId` dedupe id.
    pub request_id: String,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Media the bytes belong to (JSON form only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_media_id: Option<String>,
    /// Raw bytes, base64-encoded (JSON form only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Provider failure message for this request (JSON form only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Provider presence + relay meta publish (L01).
///
/// `ready: false` unmarks the socket and may invalidate the room's viewers.
/// The same wire name travels S2C as the ABR stored reply (see
/// `LocalMediaReadyReplyMessage`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:ready"
pub struct LocalMediaReadyMessage {
    /// Message name, fixed to `local-media:ready`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Provider's local media id.
    pub local_media_id: String,
    /// Display name of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// File size in bytes (`size` is accepted as an alias on the wire).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Alias for `sizeBytes` the old client sends; `sizeBytes` wins when
    /// both are present. Never serialized by the server (C2S only).
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "size")]
    pub size_alias: Option<u64>,
    /// MIME type of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// `false` unmarks the provider; defaults to `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
}

/// ABR rendition-set publish for a parent file (L03).
///
/// 1–8 renditions; the sender must own the parent meta. Success fans out
/// `room:snapshot` and replies S2C `local-media:ready` for the parent.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:abr:publish"
pub struct AbrPublishMessage {
    /// Message name, fixed to `local-media:abr:publish`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Parent local media id the renditions belong to.
    pub parent_local_media_id: String,
    /// Parent duration in seconds.
    pub duration_sec: f64,
    /// Rendition objects (`localMediaId`, `height`, …), 1–8 entries.
    pub variants: Vec<AbrVariant>,
}

/// Range-route capability rotation (L01).
///
/// Answers `session:capabilities` + `viewerToken` on the sender's socket.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "viewer:remint"
pub struct ViewerRemintMessage {
    /// Message name, fixed to `viewer:remint`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
}
