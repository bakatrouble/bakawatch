//! S2C notices: deletion, rejection, admission, capabilities, clock, errors.
//!
//! Small notices that answer one socket (or fan out without a projection).
//! Serialised by the constructors in `realtime::dispatch`, so the AsyncAPI
//! document is generated from the types the server really sends.

use serde::{Deserialize, Serialize};

use crate::realtime::state::Role;

/// `room:deleted` payload: the deleted room id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomDeletedPayload {
    /// Deleted room id.
    pub room_id: String,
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
    pub payload: RoomDeletedPayload,
}

/// `room:join:rejected` payload: the reject reason plus the room id (null
/// when no room was resolved).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomJoinRejectedPayload {
    /// Reject reason (`password_required`, `slug_taken`, …).
    pub reason: String,
    /// Room id, null when no room was resolved.
    pub room_id: Option<String>,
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
    pub payload: RoomJoinRejectedPayload,
}

/// `room:admission:changed` payload: the public admission view after the
/// change (never the password hash/salt).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AdmissionChangedPayload {
    /// Room the event belongs to.
    pub room_id: String,
    /// Post-change admission version.
    pub admission_version: u64,
    /// Whether a join password is set.
    pub join_password_enabled: bool,
    /// When the password was last changed, null when never.
    pub join_password_updated_at: Option<i64>,
    /// Default role for newly joined users.
    pub default_join_role: Role,
    /// Structure revision that moved.
    pub structural_revision: u64,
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
    pub payload: AdmissionChangedPayload,
}

/// `session:capabilities` payload for the joined user. `viewerToken` rides
/// along only for local-file rooms (absent otherwise).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct SessionCapabilitiesPayload {
    /// Room the capabilities belong to.
    pub room_id: String,
    /// Joined user id.
    pub user_id: String,
    /// Room role of the user.
    pub role: Role,
    /// Whether the user may mutate (false for guests).
    pub can_mutate: bool,
    /// Range-route capability, present for local-file rooms only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_token: Option<String>,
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
    pub payload: SessionCapabilitiesPayload,
}

/// `session:clock` payload (heartbeat): the server wall clock plus the
/// round-trip time of the pong.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct SessionClockPayload {
    /// Server wall clock (ms).
    pub server_now_ms: u64,
    /// Round-trip time (ms) of the pong.
    pub rtt_ms: u64,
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
    pub payload: SessionClockPayload,
}

/// `room:error` payload: the error code plus the optional detail the
/// failing path carries — `reason` for resolver/preview failures,
/// `retryAfterMs` for `rate_limited` only. Matches
/// [`crate::realtime::dispatch::router::error_event`] and the preview
/// failure events.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomErrorPayload {
    /// Error code (`invalid_payload`, `rate_limited`, …).
    pub code: String,
    /// Failure reason for resolver/preview failures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Retry delay (ms); rides along on `rate_limited` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

/// Server-to-client room error (PLAN §2.3).
///
/// Codes include `invalid_payload`, `unauthorized`, `rate_limited`,
/// `room_not_found`, `internal`, `target_not_in_room`, `preview_not_found`,
/// `confirm_mismatch`, `create_forbidden`, `slug_taken`, `slug_invalid`,
/// `playlist_limit`, `ssrf_blocked`, `resolve_failed`,
/// `cannot_change_owner`, and `item_not_found`. `retryAfterMs` rides along on
/// `rate_limited` only; `reason` carries the resolver/preview detail.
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
    /// `{code, reason?, retryAfterMs?}`.
    pub payload: RoomErrorPayload,
}
