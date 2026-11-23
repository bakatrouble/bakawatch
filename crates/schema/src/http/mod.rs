//! Wire DTOs for the HTTP endpoints (`bakawatch_api::routes`): request and response
//! bodies plus query structs. The oas-forge `@openapi` markers travel with
//! the structs, so the generated document is unchanged by the move.

pub mod account;
pub mod admin;
pub mod identity;
pub mod media;
pub mod rooms;
pub mod system;

pub use account::auth::{AuthUser, Credentials, LogoutResponse};
pub use account::delete::{DeleteAccountRequest, DeleteAccountResponse};
pub use account::display::DisplayNameBody;
pub use account::me::{MeResponse, MeUser};
pub use account::oidc::CallbackQuery;
pub use account::oidc_link::{ProviderSelect, UnlinkResponse};
pub use account::password::PasswordRequest;
pub use admin::rooms::{AdminRoomRow, AdminRoomsResponse};
pub use admin::users::{AdminUserRow, ListQuery, PatchUser};
pub use identity::AnonymousIdentity;
pub use media::check::{CheckFailure, CheckSuccess, MediaCheckBody};
pub use media::hls::HlsQuery;
pub use media::range::LocalQuery;
pub use rooms::mine::{CurrentItem, MyRoomRow, MyRoomsResponse};
pub use rooms::playlist::{
    AddLocalRequest, AddUrlRequest, ImportRequest, ImportResponse, MoveRequest, PlaylistAuthBody,
    PlaylistStateResponse, RenameRequest,
};
pub use rooms::room::{DeleteRequest, ParticipantRoleRequest};
pub use rooms::settings::RoomSettingsPatch;
pub use system::health::{HealthResponse, HealthYtDlp, ReadyResponse, YtDlpMetricsBody};
pub use system::problem::ProblemBody;
pub use system::rate_limit::{LimitRejections, RateLimitLimits, RateLimitSnapshot};
