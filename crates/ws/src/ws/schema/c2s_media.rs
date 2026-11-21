//! Flat C2S local-media and presence messages.
//!
//! Presence message types (`participant:update`, `seek:preview`,
//! `viewer:media:preferences`) live in [`bakasync_domain::presence_msg`]
//! (SYNC-204 step 3) and are re-exported here. The local-media provider
//! messages stay here — realtime never decodes them.

use serde::{Deserialize, Serialize};

use super::Envelope;
use bakasync_media::local::hls::AbrVariant;

pub use bakasync_domain::presence_msg::{
    ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};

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
    #[serde(rename = "type", default)]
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
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Provider's local media id.
    pub local_media_id: String,
    /// Display name of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// File size in bytes.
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
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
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
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
}
