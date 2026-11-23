//! `GET /api/me`: current user, site role, login methods, and room-creation
//! rights.
//!
//! Identity comes from the session extractor in
//! [`crate::session`] — the same session mechanism as the A01 auth
//! routes, no second session system. A disabled account (or a missing row)
//! is treated as anonymous. Store errors fail closed with `500`.
//!
//! Shape: `{user: null | {id, username, siteRole}, loginMethods,
//! canCreateRooms, canChooseSlug}`. Anonymous callers get `user: null`,
//! `canCreateRooms = ALLOW_ANONYMOUS`, `canChooseSlug = false`.
//! Logged-in callers get `canCreateRooms = canChooseSlug = true`.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use tower_sessions::Session;

use crate::routes::http_problem::problem_response;
use bakawatch_config::ServeConfig;
use bakawatch_schema::http::{MeResponse, MeUser};
use bakawatch_store::Store;

/// Config knobs this route reads (copied out of [`ServeConfig`]).
#[derive(Debug, Clone)]
pub struct MeConfig {
    /// `ALLOW_ANONYMOUS`: anonymous `canCreateRooms`.
    pub allow_anonymous: bool,
}

impl From<&ServeConfig> for MeConfig {
    fn from(cfg: &ServeConfig) -> Self {
        Self {
            allow_anonymous: cfg.allow_anonymous,
        }
    }
}

/// Shared handler state: the connected store plus config.
#[derive(Debug, Clone)]
pub struct MeState {
    /// The store (accounts).
    pub store: Store,
    /// Copied from [`ServeConfig`] at startup.
    pub config: MeConfig,
}

impl MeState {
    /// Build handler state from the store and config.
    #[must_use]
    pub fn new(store: Store, config: MeConfig) -> Self {
        Self { store, config }
    }
}

/// Read your identity and room rights.
/// Always `200` except for a backend failure (`500`).
/// @route GET /api/me
/// @tag Account
/// @scope http
/// @security none
/// @return 200: $MeResponse "Current user or anonymous rights"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn me(State(state): State<MeState>, session: Session) -> Response {
    let Ok(view) = bakawatch_auth::account::me_view(
        &state.store.accounts,
        &state.store.identities,
        &session,
        state.config.allow_anonymous,
    )
    .await
    else {
        return backend_unavailable();
    };
    let body = MeResponse {
        user: view.user.map(|user| MeUser {
            id: user.id,
            username: user.username,
            display_name: user.display_name,
            site_role: user.site_role,
        }),
        login_methods: view.login_methods,
        can_create_rooms: view.can_create_rooms,
        can_choose_slug: view.can_choose_slug,
    };
    // `Json` serializes on the way out: a serialization failure becomes
    // axum's 500 (never a panic), so no `expect` is needed here.
    (StatusCode::OK, Json(body)).into_response()
}

/// `500 internal_error`: the account or identity read failed.
fn backend_unavailable() -> Response {
    problem_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        Some("authentication backend unavailable"),
    )
}

/// Route for `GET /api/me`. The caller wraps the merged app in the
/// [`session_layer`](crate::session::layer::session_layer) middleware.
pub fn router(state: MeState) -> Router {
    Router::new().route("/me", get(me)).with_state(state)
}
