//! The client-facing room-security block: the join-password flag and the
//! admission and role settings. The hash and salt stay server-side, so this
//! is the only security shape a client ever sees.

use serde::{Deserialize, Serialize};

use crate::room::{Role, RoomState};

/// The client-facing room-security view: exactly `{joinPasswordEnabled,
/// joinPasswordUpdatedAt, admissionVersion, defaultJoinRole}`. The hash and
/// salt are never included.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSecurityPublic {
    pub join_password_enabled: bool,
    #[serde(
        with = "time::serde::rfc3339::option",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub join_password_updated_at: Option<time::OffsetDateTime>,
    pub admission_version: u64,
    pub default_join_role: Role,
}

impl From<&RoomState> for RoomSecurityPublic {
    /// The projection of the room's security block for clients.
    fn from(state: &RoomState) -> Self {
        let security = &state.room_security;
        Self {
            join_password_enabled: security.join_password_enabled,
            join_password_updated_at: security.join_password_updated_at,
            admission_version: security.admission_version,
            default_join_role: security.default_join_role,
        }
    }
}
