//! Per-session notices: capabilities and the clock report.

use serde::{Deserialize, Serialize};

use crate::room::Role;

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
