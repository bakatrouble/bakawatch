//! HTTP OpenAPI spec (PLAN §3, `utoipa 6.0.0`): served at `GET /api.json`.
//!
//! [`ApiDoc`] lists every path in PLAN §2.2 plus the components for the
//! request and response types. The `#[utoipa::path]` annotations live next
//! to the handlers; this module only aggregates them and serves the JSON
//! document (title `bakasync`, version = the crate version).

use axum::{Json, Router, routing::get};
use utoipa::OpenApi;

/// bakasync HTTP API (PLAN §2.2). Served as JSON from [`router`].
#[derive(utoipa::OpenApi)]
#[openapi(
    info(title = "bakasync"),
    paths(
        crate::routes::health::health,
        crate::routes::health::ready,
        crate::routes::media_check::check_handler,
        crate::media::proxy::handler::proxy_handler,
        crate::routes::local::local_upload_disabled,
        crate::routes::local_range::local_range_handler,
        crate::routes::local_hls::master_handler,
        crate::routes::local_hls::variant_handler,
        crate::routes::me::me,
        crate::routes::my_rooms::list_my_rooms,
        crate::routes::rooms::delete_room_handler,
        crate::routes::admin::list_users,
        crate::routes::admin::patch_user,
        crate::routes::admin_rooms::list_rooms,
        crate::auth::routes::register,
        crate::auth::routes::login,
        crate::auth::routes::logout,
        crate::auth::oidc_routes::login,
        crate::auth::oidc_routes::callback,
        crate::auth::oidc_link::link,
        crate::auth::oidc_link::unlink,
        crate::auth::account_routes::change_password,
        crate::auth::account_display::set_display_name,
        crate::auth::account_delete::delete_account
    ),
    components(schemas(
        crate::auth::account_display::DisplayNameRequest,
        crate::auth::account_display::DisplayNameResponse,
        crate::auth::account_delete::DeleteAccountRequest,
        crate::routes::me::MeUser,
        crate::routes::me::MeResponse,
        crate::routes::my_rooms::MyRoomRow,
        crate::routes::my_rooms::MyRoomsResponse,
        crate::auth::routes::RegisterRequest,
        crate::auth::routes::LoginRequest,
        crate::auth::routes::AuthUser,
        crate::auth::account_routes::PasswordRequest,
        crate::routes::rooms::DeleteRequest,
        crate::routes::admin::PatchUser,
        crate::routes::admin::AdminUserRow,
        crate::routes::admin::ListQuery,
        crate::routes::admin_rooms::AdminRoomRow,
        crate::routes::media_check::MediaCheckRequest,
        crate::routes::media_check::CheckSuccess,
        crate::routes::media_check::CheckFailure,
        crate::auth::oidc_routes::CallbackQuery,
        crate::auth::oidc_link::ProviderSelect,
        crate::routes::local_range::LocalQuery,
        crate::routes::local_hls::HlsQuery,
        crate::media::resolve::PlaybackMode,
        crate::realtime::state::OwnerKind
    ))
)]
pub struct ApiDoc;

/// Serve the spec: [`ApiDoc`] with the version set to the crate version.
async fn api_json() -> Json<utoipa::openapi::OpenApi> {
    let mut spec = ApiDoc::openapi();
    spec.info.version = env!("CARGO_PKG_VERSION").to_owned();
    Json(spec)
}

/// Router serving `GET /api.json`. Merge with the other routers.
pub fn router() -> Router {
    Router::new().route("/api.json", get(api_json))
}
