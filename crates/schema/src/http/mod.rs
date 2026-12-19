//! Wire DTOs for the HTTP endpoints (`bakawatch_api::routes`): request and response
//! bodies plus query structs. The oas-forge `@openapi` markers travel with
//! the structs, so the generated document is unchanged by the move.

use serde::{Deserialize, Serialize};

pub mod account;
pub mod admin;
pub mod media;
pub mod rooms;
pub mod system;

pub use account::CallbackQuery;
pub use account::DisplayNameBody;
pub use account::PasswordRequest;
pub use account::{AuthPolicy, AuthUser, Credentials, LogoutResponse};
pub use account::{DeleteAccountRequest, DeleteAccountResponse};
pub use account::{MeResponse, MeUser};
pub use account::{ProviderSelect, UnlinkResponse};
pub use admin::{AdminIdentityLink, AdminUserRow, ListQuery, PatchUser};
pub use admin::{AdminRoomRow, AdminRoomsResponse};
pub use media::LocalQuery;
pub use media::{CheckFailure, CheckSuccess, MediaCheckBody};
pub use rooms::RoomSettingsPatch;
pub use rooms::{
    AddLocalRequest, AddUrlRequest, ImportRequest, ImportResponse, MoveRequest, PlaylistAuthBody,
    PlaylistStateResponse,
};
pub use rooms::{CreateRoomRequest, CreateRoomResponse};
pub use rooms::{CurrentItem, MyRoomRow, MyRoomsResponse};
pub use rooms::{DeleteRequest, ParticipantKickRequest, ParticipantRoleRequest};
pub use system::ProblemBody;
pub use system::{
    HealthResponse, HealthYtDlp, ReadyResponse, TelemetryResponse, ValkeyStatus, VersionResponse,
};
pub use system::{LimitRejections, RateLimitLimits, RateLimitSnapshot};

// Shared anonymous identity pair for REST mutation bodies.
//
// Logged-in callers authenticate with the session cookie and omit the
// pair; anonymous callers attach the browser-kept `userId + userSecret`
// pair. The pair nests as a typed `identity` field so the shape is declared
// once instead of repeated on every DTO.

/// Anonymous caller identity: the browser-kept pair, verified against the
/// stored hash when no session is present. Both members are optional so an
/// absent `identity` object and `{}` behave the same (no identity).
/// @openapi
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnonymousIdentity {
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_secret: Option<String>,
}

impl AnonymousIdentity {
    /// Borrowed id, when present.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    /// Borrowed secret, when present.
    #[must_use]
    pub fn secret(&self) -> Option<&str> {
        self.user_secret.as_deref()
    }
}
