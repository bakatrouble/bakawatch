//! Flat C2S local-media, presence, and P2P signaling messages.
//!
//! Chunk/ready/ABR-publish need owner or moderator (§2.4); signaling is never
//! gated so a guest viewer can offer/answer the provider (L02). `viewer:remint`
//! rotates the range-route capability. `participant:update`, `seek:preview`,
//! and `viewer:media:preferences` are owner/moderator mutations with live
//! handlers (SYNC-94/95/96); the `seek:preview` and `participant:update` WS
//! buckets from §2.7 still apply.

use serde::{Deserialize, Serialize};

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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Whether the sender's player is paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    /// Whether the sender's player is buffering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loading: Option<bool>,
    /// Sender's playback error; `null`/`""` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Probe target in ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_ms: Option<f64>,
    /// `true` sets the preview, `false` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Playlist item the choice applies to; must exist in the playlist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// Rendition choice; `null` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
    /// Caption-track choice (`null` disables captions explicitly).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_track_id: Option<String>,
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Provider's local media id.
    pub local_media_id: String,
    /// Display name of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// File size in bytes (`size` is accepted as an alias on the wire).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Parent local media id the renditions belong to.
    pub parent_local_media_id: String,
    /// Parent duration in seconds.
    pub duration_sec: f64,
    /// Rendition objects (`localMediaId`, `height`, …), 1–8 entries.
    pub variants: Vec<serde_json::Value>,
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
}

/// P2P WebRTC signal, canonical name (L02, C2S side).
///
/// Validated and forwarded to the target user's socket only; the sender gets
/// a reply solely on rejection. Never gated, so guests can offer/answer.
/// The same wire name travels S2C as the forwarded echo (see
/// `LocalMediaSignalReceiveMessage`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:webrtc:signal"
pub struct LocalMediaSignalMessage {
    /// Message name, fixed to `local-media:webrtc:signal`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Receiving participant (must be in the same room).
    pub target_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: serde_json::Value,
}

/// P2P WebRTC signal, legacy bare name (L02, C2S only).
///
/// Accepted like the canonical name; the S2C echo always uses the canonical
/// `local-media:webrtc:signal` name.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "webrtc:signal"
pub struct WebrtcSignalLegacyMessage {
    /// Message name, fixed to `webrtc:signal`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Receiving participant (must be in the same room).
    pub target_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: serde_json::Value,
}
