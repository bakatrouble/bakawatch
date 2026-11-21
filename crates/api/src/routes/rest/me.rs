//! `GET /api/me`: current user, site role, login methods, and room-creation
//! rights (`PLAN.md` §2.2).
//!
//! Identity comes from the session extractor in
//! [`crate::auth::sessions`] — the same session mechanism as the A01 auth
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

use crate::auth::caller;
use crate::auth::oidc_identity::OidcStore;
use crate::config::ServeConfig;
use crate::routes::rest::http_problem::problem_response;
use crate::routes::rest::schema::me::{MeResponse, MeUser};
use bakasync_store::AccountRepo;
use bakasync_store::valkey::Store;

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

/// Shared handler state: the account backend plus config.
#[derive(Debug, Clone)]
pub struct MeState<S = Store> {
    /// Account rows (Valkey in prod, fake in tests).
    pub accounts: S,
    /// Copied from [`ServeConfig`] at startup.
    pub config: MeConfig,
}

impl<S> MeState<S> {
    /// Build handler state from a backend and config.
    pub fn new(accounts: S, config: MeConfig) -> Self {
        Self { accounts, config }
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
pub async fn me<S>(State(state): State<MeState<S>>, session: Session) -> Response
where
    S: AccountRepo + OidcStore + Clone + Send + Sync + 'static,
{
    let account = match caller::session_account(&state.accounts, &session).await {
        Ok(account) => account,
        Err(_) => return backend_unavailable(),
    };
    let body = match account {
        Some(row) => {
            let identities = match state.accounts.load_identities(&row.uid).await {
                Ok(identities) => identities,
                Err(_) => return backend_unavailable(),
            };
            MeResponse {
                user: Some(MeUser {
                    id: row.uid.clone(),
                    username: row.username.clone(),
                    display_name: row.display_name.clone(),
                    site_role: row.site_role.clone(),
                }),
                login_methods: caller::login_methods(&row, &identities),
                can_create_rooms: true,
                can_choose_slug: true,
            }
        }
        None => MeResponse {
            user: None,
            login_methods: Vec::new(),
            can_create_rooms: state.config.allow_anonymous,
            can_choose_slug: false,
        },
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
/// [`session_layer`](crate::auth::sessions::session_layer) middleware.
pub fn router<S>(state: MeState<S>) -> Router
where
    S: AccountRepo + OidcStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/me", get(me::<S>))
        .with_state(state)
}
