//! Flat S2C media events: preview/import results, relay reads, ABR replies,
//! and the forwarded P2P signal.

use serde::{Deserialize, Serialize};

/// Stored preview enumeration for one `playlist:preview` (T23).
///
/// Answers the sender's socket only. Entries render without the stored URL;
/// `truncated` marks cuts at `PLAYLIST_IMPORT_MAX_ITEMS`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:preview:result"
pub struct PreviewResultMessage {
    /// Message name, fixed to `playlist:preview:result`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Preview id to pass to `playlist:import`.
    pub preview_id: String,
    /// True when enumeration was cut at the import cap.
    pub truncated: bool,
    /// `{entryId, index, title, durationSeconds?, isLive, duplicate,
    /// unavailable?}` entries.
    pub entries: Vec<serde_json::Value>,
}

/// Per-entry import outcome (T24).
///
/// Answers the sender's socket only; `added` items carry `{entryId, itemId}`,
/// skipped/failed entries carry `{entryId, reason}`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:import:result"
pub struct ImportResultMessage {
    /// Message name, fixed to `playlist:import:result`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Entries that became playlist items, in request order.
    pub added: Vec<serde_json::Value>,
    /// Entries not added without an error.
    pub skipped: Vec<serde_json::Value>,
    /// Entries not added because of an error.
    pub failed: Vec<serde_json::Value>,
}

/// Ask the provider for `[start, end]` of a local file (L01, S2C).
///
/// `targetUserId` addresses the owner's socket; other members ignore it.
/// Fully flat: no nested `payload` object.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:read"
pub struct LocalMediaReadMessage {
    /// Message name, fixed to `local-media:read`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the read belongs to.
    pub room_id: String,
    /// Parked read this addresses; doubles as the `requestId` dedupe id.
    pub request_id: String,
    /// Owner socket this targets.
    pub target_user_id: String,
    /// Provider's local media id.
    pub local_media_id: String,
    /// First byte wanted (inclusive).
    pub start: u64,
    /// Last byte wanted (inclusive).
    pub end: u64,
}

/// ABR stored reply for a parent file (L03, S2C side of `local-media:ready`).
///
/// Sent to the publishing provider after the record is stored; the room
/// learns the new renditions through `room:snapshot` instead.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:ready"
pub struct LocalMediaReadyReplyMessage {
    /// Message name, fixed to `local-media:ready`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the media belongs to.
    pub room_id: String,
    /// Parent local media id the ABR record was stored on.
    pub local_media_id: String,
}

/// Forwarded P2P signal (L02, S2C side of `local-media:webrtc:signal`).
///
/// Rebuilt from the validated C2S fields with the sender as `fromUserId`;
/// unknown C2S fields are stripped. Delivered to the target user's sockets
/// only — never fanned out to the room.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:webrtc:signal"
pub struct LocalMediaSignalReceiveMessage {
    /// Message name, fixed to `local-media:webrtc:signal`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room both peers share.
    pub room_id: String,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Signaling sender.
    pub from_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: serde_json::Value,
}
