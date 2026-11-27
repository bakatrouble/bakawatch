//! Admission notices: join rejection and the public admission view.

use serde::{Deserialize, Serialize};

use crate::room::RoomState;
use crate::shared::room::security::RoomSecurityPublic;

/// `room:join:rejected` payload: the reject reason plus the room id (null
/// when no room was resolved).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomJoinRejectedPayload {
    /// Reject reason (`password_required`, `room_not_found`, …).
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
