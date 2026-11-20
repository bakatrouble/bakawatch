//! Flat S2C room events: snapshot, control, presence, and errors.
//!
//! Snapshot/control/presence ride the room fan-out (ticker and mutation
//! paths); rejection and errors answer the sender's socket only. Events that
//! carry a nested `payload` object model it as an ordinary field — the flat
//! envelope itself has no `payload` key.

use serde::{Deserialize, Serialize};

use crate::realtime::state::Playback;

/// Room structure snapshot (PLAN §2.3).
///
/// The payload carries the public security view (never hash/salt) and the
/// action log newest-first. Emitted on join and after every mutation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:snapshot"
pub struct RoomSnapshotMessage {
    /// Message name, fixed to `room:snapshot`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the snapshot belongs to.
    pub room_id: String,
    /// Full room projection: playlist, playback, participants, action log.
    pub payload: serde_json::Value,
}

/// Legacy alias of the snapshot with the same payload.
///
/// New code emits `room:snapshot`; kept because the old client accepted both
/// names.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:state"
pub struct RoomStateMessage {
    /// Message name, fixed to `room:state`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the snapshot belongs to.
    pub room_id: String,
    /// Full room projection, same shape as `room:snapshot`.
    pub payload: serde_json::Value,
}

/// Room structure-change notice (PLAN §2.3).
///
/// Emitted whenever `structural_revision` moves (join included). The join and
/// ticker shape carries `{roomId, currentIndex, playback, structuralRevision}`;
/// the playback-mutation shape carries `{generation, playback, currentIndex,
/// updatedAt, serverWallNowMs}`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:control"
pub struct RoomControlMessage {
    /// Message name, fixed to `room:control`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the event belongs to.
    pub room_id: String,
    /// Revision-scoped room state; one of the two emitter shapes.
    pub payload: RoomControlPayload,
}

/// `room:control` payload from the join and ticker emitters.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomStructurePayload {
    /// Room the state belongs to.
    pub room_id: String,
    /// Index of the current playlist item.
    pub current_index: usize,
    /// Playback anchor block of the room state.
    pub playback: Playback,
    /// Structure revision that moved.
    pub structural_revision: u64,
}

/// `room:control` payload from the playback-mutation emitter.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomPlaybackPayload {
    /// Room generation.
    pub generation: u64,
    /// Playback anchor block of the room state.
    pub playback: Playback,
    /// Index of the current playlist item.
    pub current_index: usize,
    /// Server clock (ms) of the room's last update.
    pub updated_at: i64,
    /// Server wall clock (ms) when the event was published.
    pub server_wall_now_ms: i64,
}

/// The two `room:control` payload shapes, told apart by their keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
/// @openapi
pub enum RoomControlPayload {
    /// Join and ticker shape.
    Structure(RoomStructurePayload),
    /// Playback-mutation shape.
    Playback(RoomPlaybackPayload),
}

/// The room is gone (T25).
///
/// Fanned out to every socket in the room; the transport then closes member
/// sockets, so clients display this and stop sending.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:deleted"
pub struct RoomDeletedMessage {
    /// Message name, fixed to `room:deleted`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Deleted room id.
    pub room_id: String,
    /// `{roomId}` echo.
    pub payload: serde_json::Value,
}

/// Join rejection (PLAN §2.3 plus the §2.8 addition).
///
/// Reasons: `password_required`, `invalid_password`, `create_forbidden`,
/// `slug_taken`, `slug_invalid`, `custom_slug_requires_login`,
/// `rate_limited`, `identity_mismatch`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:join:rejected"
pub struct RoomJoinRejectedMessage {
    /// Message name, fixed to `room:join:rejected`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// `{reason, roomId}` — `roomId` is null when no room was resolved.
    pub payload: serde_json::Value,
}

/// Admission public view changed (password or default role).
///
/// Carries the post-change `admissionVersion`; never the password hash/salt.
/// Fanned out alongside `room:snapshot` after security mutations.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:admission:changed"
pub struct AdmissionChangedMessage {
    /// Message name, fixed to `room:admission:changed`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the event belongs to.
    pub room_id: String,
    /// Public admission view: versions, flags, default role, revision.
    pub payload: serde_json::Value,
}

/// Per-user capabilities for the joined user.
///
/// Minted on join (with `viewerToken` for local-file rooms) and re-minted on
/// `viewer:remint`. `canMutate` is false for guests.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "session:capabilities"
pub struct SessionCapabilitiesMessage {
    /// Message name, fixed to `session:capabilities`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the capabilities belong to.
    pub room_id: String,
    /// `{roomId, userId, role, canMutate, viewerToken?}`.
    pub payload: serde_json::Value,
}

/// Server clock report (heartbeat).
///
/// One per client pong, carrying `serverNowMs` and `rttMs`; the client applies
/// the NTP-style correction. Never carries `requestId`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "session:clock"
pub struct SessionClockMessage {
    /// Message name, fixed to `session:clock`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// `{serverNowMs, rttMs}`.
    pub payload: serde_json::Value,
}

/// One viewer in `presence:batch`: identity plus the live heartbeat the Users strip renders.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PresenceEntry {
    pub user_id: String,
    /// `owner`, `moderator` or `guest`.
    pub role: String,
    pub username: Option<String>,
    pub connected_at: i64,
    pub paused: bool,
    pub loading: bool,
    /// Client error text, or null when the viewer has none.
    pub error: Option<String>,
    pub current_time_ms: f64,
    /// Server clock (ms) of the viewer's last presence update.
    pub updated_at: i64,
}

/// `presence:batch` payload: one entry per participant.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PresenceBatchBody {
    pub room_id: String,
    pub entries: Vec<PresenceEntry>,
}

/// Per-user clock batch (~250 ms cadence, PLAN §2.3).
///
/// Entries carry per-user clocks plus `localPlayback` state once presence
/// write-back lands; the ticker builds them from room participants.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "presence:batch"
pub struct PresenceBatchMessage {
    /// Message name, fixed to `presence:batch`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the batch belongs to.
    pub room_id: String,
    /// `{roomId, entries}` — one entry per participant.
    pub payload: PresenceBatchBody,
}

/// Server-to-client room error (PLAN §2.3).
///
/// Codes include `invalid_payload`, `unauthorized`, `rate_limited`,
/// `room_not_found`, `internal`, `target_not_in_room`, `preview_not_found`,
/// `confirm_mismatch`, `create_forbidden`, `slug_taken`, `slug_invalid`,
/// `playlist_limit`, `ssrf_blocked`, `resolve_failed`,
/// `cannot_change_owner`, and `item_not_found`. `retryAfterMs` rides along on
/// `rate_limited` only.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:error"
pub struct RoomErrorMessage {
    /// Message name, fixed to `room:error`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// `{code, message?, retryAfterMs?, roomId?}`.
    pub payload: serde_json::Value,
}
