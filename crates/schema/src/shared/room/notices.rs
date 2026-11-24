//! S2C notices: deletion, rejection, admission, capabilities, clock, errors.
//!
//! Pure serde notices with no transport dependency.

use serde::{Deserialize, Serialize};

use crate::room::{Role, RoomState};
use crate::room::{RoomSecurityPublic, public_projection};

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

impl RoomDeletedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:deleted";

    /// Build the room-gone notice for `room_id`.
    #[must_use]
    pub fn new(room_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            payload: RoomDeletedPayload {
                room_id: room_id.to_owned(),
            },
        }
    }
}

/// `room:renamed` payload: the old room id and the slug the room moved to.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomRenamedPayload {
    /// Room id before the rename (the socket's old slug).
    pub room_id: String,
    /// Room id after the rename: the slug to re-join.
    pub next_room_id: String,
}

/// The room moved to a new slug (owner rename).
///
/// Fanned out on the old slug's channel, so every socket still joined to the
/// old slug hears it. Clients re-join `nextRoomId` and update their URL; the
/// old slug is dead from this point on.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:renamed"
pub struct RoomRenamedMessage {
    /// Message name, fixed to `room:renamed`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room id before the rename (the channel the event travels on).
    pub room_id: String,
    /// `{roomId, nextRoomId}`.
    pub payload: RoomRenamedPayload,
}

impl RoomRenamedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:renamed";

    /// Build the move notice from `old_room_id` to `next_room_id`.
    #[must_use]
    pub fn new(old_room_id: &str, next_room_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: old_room_id.to_owned(),
            payload: RoomRenamedPayload {
                room_id: old_room_id.to_owned(),
                next_room_id: next_room_id.to_owned(),
            },
        }
    }
}

/// `room:kicked` payload: the room the socket was removed from.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomKickedPayload {
    /// Room the socket was removed from.
    pub room_id: String,
}

/// The socket was removed from the room by a moderator or the owner.
///
/// Sent only to the removed user's sockets in the room. The socket leaves
/// the room (the transport drops its membership); the client shows the
/// notice and leaves the room page. The user may rejoin at once.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:kicked"
pub struct RoomKickedMessage {
    /// Message name, fixed to `room:kicked`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the socket was removed from.
    pub room_id: String,
    /// `{roomId}` echo.
    pub payload: RoomKickedPayload,
}

impl RoomKickedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:kicked";

    /// Build the removal notice for `room_id`.
    #[must_use]
    pub fn new(room_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            payload: RoomKickedPayload {
                room_id: room_id.to_owned(),
            },
        }
    }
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

/// Join rejection.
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

impl RoomJoinRejectedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:join:rejected";

    /// Build the rejection for `reason`; `room_id` is null when unresolved.
    #[must_use]
    pub fn new(reason: &str, room_id: Option<&str>) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            payload: RoomJoinRejectedPayload {
                reason: reason.to_owned(),
                room_id: room_id.map(str::to_owned),
            },
        }
    }
}

/// `room:admission:changed` payload: the public admission view nested as a
/// typed field, plus the room id and the structure revision that moved
/// (never the password hash/salt).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AdmissionChangedPayload {
    /// Room the event belongs to.
    pub room_id: String,
    /// Public admission view (enabled flag, timestamps, version, role).
    pub security: RoomSecurityPublic,
    /// Structure revision that moved.
    pub structural_revision: u64,
}

/// Admission public view changed (password or default role).
///
/// Carries the nested public `security` view; never the password hash/salt.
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

impl AdmissionChangedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:admission:changed";

    /// Build the admission notice from `state` (public view only).
    #[must_use]
    pub fn of(state: &RoomState) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: state.room_id.clone(),
            payload: AdmissionChangedPayload {
                room_id: state.room_id.clone(),
                security: public_projection(state),
                structural_revision: state.structural_revision,
            },
        }
    }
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

impl SessionCapabilitiesMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "session:capabilities";

    /// Build the capabilities for `user_id`; `viewer_token` rides along for
    /// local-file rooms only (`None` omits it).
    #[must_use]
    pub fn new(room_id: &str, user_id: &str, role: Role, viewer_token: Option<&str>) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            payload: SessionCapabilitiesPayload {
                room_id: room_id.to_owned(),
                user_id: user_id.to_owned(),
                role,
                can_mutate: !matches!(role, Role::Guest),
                viewer_token: viewer_token.map(str::to_owned),
            },
        }
    }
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

impl SessionClockMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "session:clock";

    /// Build the clock report for one pong.
    #[must_use]
    pub fn new(server_now_ms: u64, rtt_ms: u64) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            payload: SessionClockPayload {
                server_now_ms,
                rtt_ms,
            },
        }
    }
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

/// Server-to-client room error.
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

impl RoomErrorMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:error";

    /// Build the error for `code`; `retry_after_ms` rides along on
    /// `rate_limited` only.
    #[must_use]
    pub fn new(code: &str, retry_after_ms: Option<u64>) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            payload: RoomErrorPayload {
                code: code.to_owned(),
                reason: None,
                retry_after_ms,
            },
        }
    }

    /// Build the error for `code` with a failure `reason` (resolver/preview
    /// failures).
    #[must_use]
    pub fn with_reason(code: &str, reason: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            payload: RoomErrorPayload {
                code: code.to_owned(),
                reason: Some(reason.to_owned()),
                retry_after_ms: None,
            },
        }
    }
}
