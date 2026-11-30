//! Room join and session schemas: the join payload (C2S), the join rejection and
//! admission view, and the per-session capabilities and clock notices (S2C).
//!
//! Pure serde types with no transport dependency.

use crate::room::Role;
use crate::room::RoomState;
use crate::shared::room::security::RoomSecurityPublic;
use crate::ws::Envelope;
use serde::{Deserialize, Serialize};

/// Session kind from `room:join`. Defaults to `room`.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionKind {
    #[default]
    Room,
    Player,
    Control,
    Embed,
}

/// Client-to-server room join request.
///
/// Joins an existing room only: a missing `roomId` is refused with
/// `room_not_found`. Rooms are created with `POST /api/rooms`. Anonymous
/// sockets send `userId` + `userSecret`; logged-in session-cookie users omit
/// both.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:join"
pub struct RoomJoinMessage {
    /// Message name, fixed to `room:join`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Anonymous identity handle; absent for session-cookie users.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// Anonymous identity secret (server stores only a hash).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_secret: Option<String>,
    /// Room join password, when the room has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password: Option<String>,
    /// Display name for anonymous users.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Surface joining.
    #[serde(default)]
    pub session_kind: SessionKind,
}

/// `room:join:rejected` payload: the reject reason plus the room id (null
/// when no room was resolved).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomJoinRejectedPayload {
    /// Reject reason (`password_required`, `room_not_found`, ...).
    pub reason: String,
    /// Room id, null when no room was resolved.
    pub room_id: Option<String>,
}

/// Join rejection.
///
/// Reasons: `password_required`, `invalid_password`, `room_not_found`,
/// `invalid_payload`, `rate_limited`, `identity_mismatch`.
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
/// typed field, plus the room id and the live revision of the commit
/// (never the password hash/salt).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AdmissionChangedPayload {
    /// Room the event belongs to.
    pub room_id: String,
    /// Public admission view (enabled flag, timestamps, version, role).
    pub security: RoomSecurityPublic,
    /// Live revision of the commit that changed the admission view.
    pub revision: u64,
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
}

impl From<&RoomState> for AdmissionChangedMessage {
    /// Build the admission notice from `state` (public view only).
    fn from(state: &RoomState) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: state.room_id.clone(),
            payload: AdmissionChangedPayload {
                room_id: state.room_id.clone(),
                security: RoomSecurityPublic::from(state),
                revision: state.revision,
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

impl RoomJoinMessage {
    /// Accounts join under their display name (else the username): an explicit
    /// `username` still wins, anonymous petnames are untouched.
    pub fn fill_account_name(&mut self, presence_name: Option<&str>) {
        if self.username.is_none()
            && let Some(name) = presence_name
            && !name.trim().is_empty()
        {
            self.username = Some(name.to_owned());
        }
    }
}
