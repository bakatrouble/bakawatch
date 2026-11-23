//! Public room-security projection: the join-password flag and the
//! admission and role settings a client may see.

use serde::{Deserialize, Serialize};

use super::state::{Role, RoomState};

/// The client-facing room-security view: exactly `{joinPasswordEnabled,
/// joinPasswordUpdatedAt, admissionVersion, defaultJoinRole}`. The hash and
/// salt are never included.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSecurityPublic {
    pub join_password_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password_updated_at: Option<i64>,
    pub admission_version: u64,
    pub default_join_role: Role,
}

/// Build the client-facing projection of the room's security block.
#[must_use]
pub fn public_projection(state: &RoomState) -> RoomSecurityPublic {
    let security = &state.room_security;
    RoomSecurityPublic {
        join_password_enabled: security.join_password_enabled,
        join_password_updated_at: security.join_password_updated_at,
        admission_version: security.admission_version,
        default_join_role: security.default_join_role,
    }
}
