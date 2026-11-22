//! Admin user management:
//! `GET /api/admin/users`, `PATCH /api/admin/users/{uid}`.
//!
//! Admin only: no session (or a disabled account) is `401`, a non-admin
//! session is `403`. Listing is paginated (`limit` default 50, max 200,
//! `offset` default 0) over users sorted by lowercase username. Patching sets
//! the site role (`user`/`admin`) and/or the disabled flag; an admin cannot
//! disable or demote themselves (`400 self_action_forbidden`). Disabling
//! revokes every session of the target through the `user:{uid}:sessions`
//! index (shared with the A05 password change); enabling clears the flag.
//! Each change appends one `audit:admin` entry through the A06 writer, never
//! a second one. Unknown uids are `404`. Disabled accounts keep their rooms;
//! admins gain no room rights here.
//!
//! The backend seam ([`AdminBackend`]) lives in [`super::admin_store`] next
//! to the Valkey implementation, so both files stay under the 400-line cap.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use tower_sessions::{Session, SessionStore};

use crate::routes::http_problem::problem_response;
use crate::schema::admin::{ADMIN_LIST_MAX_LIMIT, AdminUserRow, ListQuery, PatchUser};
use bakasync_auth::admin::{
    AccessError, UpdateError, UserChange, UserView, admin_actor, update_user,
};
use bakasync_domain::accounts::AccountRepo;
use bakasync_store::AuditLog;
use bakasync_store::admin::AdminBackend;

#[derive(Debug, Clone)]
pub struct AdminState<A, T> {
    /// Account rows, the session index, and the audit list.
    pub backend: A,
    /// Live session records (deleted on disable).
    pub sessions: T,
}

impl<A, T> AdminState<A, T> {
    /// Build handler state from a backend and a session store.
    pub fn new(backend: A, sessions: T) -> Self {
        Self { backend, sessions }
    }
}

pub(crate) fn err(status: StatusCode, code: &str, message: &str) -> Response {
    problem_response(status, code, Some(message))
}

pub(crate) fn internal_error() -> Response {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "authentication backend unavailable",
    )
}

/// The HTTP response for a refused admin access.
pub(crate) fn access_response(error: AccessError) -> Response {
    match error {
        AccessError::Unauthenticated => err(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "authentication required",
        ),
        AccessError::Forbidden => err(StatusCode::FORBIDDEN, "forbidden", "admin role required"),
        AccessError::Internal => internal_error(),
    }
}

/// The acting admin's uid, or the `401`/`403` response. A disabled account
/// (or a missing row) resolves to anonymous, hence `401` like an absent
/// session; a live non-admin account gets `403`.
pub(crate) async fn require_admin<A: AdminBackend + AccountRepo>(
    backend: &A,
    session: &Session,
) -> Result<String, Box<Response>> {
    admin_actor(backend, session)
        .await
        .map_err(|error| Box::new(access_response(error)))
}

fn user_row(view: UserView) -> AdminUserRow {
    AdminUserRow {
        id: view.id,
        username: view.username,
        site_role: view.site_role,
        disabled: view.disabled,
        login_methods: view.login_methods,
        created_at: view.created_at,
    }
}

fn update_error_response(error: UpdateError) -> Response {
    match error {
        UpdateError::InvalidSiteRole => err(
            StatusCode::BAD_REQUEST,
            "invalid_site_role",
            "site role must be \"user\" or \"admin\"",
        ),
        UpdateError::NotFound => err(StatusCode::NOT_FOUND, "user_not_found", "no such account"),
        UpdateError::SelfAction => err(
            StatusCode::BAD_REQUEST,
            "self_action_forbidden",
            "an admin cannot disable or demote themselves",
        ),
        UpdateError::Internal => internal_error(),
    }
}

/// List users (admin only).
/// Paginated over users sorted by lowercase username.
/// @route GET /api/admin/users
/// @tag Admin
/// @scope http
/// @security sessionCookie
/// @query-param limit: u64 default=50 "Page size, clamped to 200"
/// @query-param offset: u64 default=0 "Rows to skip"
/// @return 200: Vec<$AdminUserRow> "User rows"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 403: $ProblemBody application/problem+json "Admin role required"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn list_users<A, T>(
    State(state): State<AdminState<A, T>>,
    session: Session,
    Query(query): Query<ListQuery>,
) -> Response
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    if let Err(response) = require_admin(&state.backend, &session).await {
        return *response;
    }
    let limit = query.limit.min(ADMIN_LIST_MAX_LIMIT);
    match bakasync_auth::admin::list_users(&state.backend, limit, query.offset).await {
        Ok(views) => (
            StatusCode::OK,
            Json(views.into_iter().map(user_row).collect::<Vec<_>>()),
        )
            .into_response(),
        Err(_) => internal_error(),
    }
}

/// Set a user's site role and/or disabled flag.
/// Each applied change appends one `audit:admin` entry. Disabling revokes
/// every session of the target; an empty body is a no-op returning the
/// current row.
/// @route PATCH /api/admin/users/{uid}
/// @tag Admin
/// @scope http
/// @security sessionCookie
/// @path-param uid: String "Target account uid"
/// @body $PatchUser "Site role and/or disabled flag"
/// @return 200: $AdminUserRow "Updated row"
/// @return 400: $ProblemBody application/problem+json "Bad site role or self demote/disable"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 403: $ProblemBody application/problem+json "Admin role required"
/// @return 404: $ProblemBody application/problem+json "Unknown account"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn patch_user<A, T>(
    State(state): State<AdminState<A, T>>,
    session: Session,
    Path(uid): Path<String>,
    Json(body): Json<PatchUser>,
) -> Response
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    let actor = match require_admin(&state.backend, &session).await {
        Ok(uid) => uid,
        Err(response) => return *response,
    };
    let change = UserChange {
        site_role: body.site_role,
        disabled: body.disabled,
    };
    match update_user(&state.backend, &state.sessions, &actor, &uid, &change).await {
        Ok(view) => (StatusCode::OK, Json(user_row(view))).into_response(),
        Err(error) => update_error_response(error),
    }
}

/// Routes for the two admin endpoints. The caller wraps the merged app in
/// the [`session_layer`](crate::session::layer::session_layer) middleware.
pub fn router<A, T>(state: AdminState<A, T>) -> Router
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/admin/users", get(list_users::<A, T>))
        .route("/admin/users/{uid}", patch(patch_user::<A, T>))
        .with_state(state)
}
