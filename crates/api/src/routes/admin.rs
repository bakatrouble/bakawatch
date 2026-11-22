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

use super::admin_store::{audit_entry, revoke_all_sessions};
use crate::routes::http_problem::problem_response;
use crate::schema::admin::{ADMIN_LIST_MAX_LIMIT, AdminUserRow, ListQuery, PatchUser};
use bakasync_auth::caller;
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::accounts::StoredAccount;
use bakasync_store::AuditLog;
use bakasync_store::admin::AdminBackend;

/// Shared handler state: the account backend plus the live session records.
/// `T` deletes the revoked records.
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

/// The acting admin's uid, or the `401`/`403` response. A disabled account
/// (or a missing row) resolves to anonymous, hence `401` like an absent
/// session; a live non-admin account gets `403`.
pub(crate) async fn require_admin<A: AdminBackend + AccountRepo>(
    backend: &A,
    session: &Session,
) -> Result<String, Box<Response>> {
    let account = caller::session_account(backend, session)
        .await
        .map_err(|_| Box::new(internal_error()))?;
    match account {
        None => Err(Box::new(err(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "authentication required",
        ))),
        Some(row) if row.site_role == "admin" => Ok(row.uid),
        Some(_) => Err(Box::new(err(
            StatusCode::FORBIDDEN,
            "forbidden",
            "admin role required",
        ))),
    }
}

/// The list row for one account: login methods come from the identities SET.
async fn user_row<A: AdminBackend>(
    backend: &A,
    account: &StoredAccount,
) -> Result<AdminUserRow, Box<Response>> {
    let identities = backend
        .load_identities(&account.uid)
        .await
        .map_err(|_| Box::new(internal_error()))?;
    Ok(AdminUserRow {
        id: account.uid.clone(),
        username: account.username.clone(),
        site_role: account.site_role.clone(),
        disabled: account.disabled,
        login_methods: caller::login_methods(account, &identities),
        created_at: account.created_at.clone(),
    })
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
    let Ok(rows) = state.backend.list_accounts().await else {
        return internal_error();
    };
    #[allow(clippy::cast_possible_truncation)]
    // clamped to ADMIN_LIST_MAX_LIMIT (200) above; fits usize.
    let limit = query.limit.min(ADMIN_LIST_MAX_LIMIT) as usize;
    let offset = usize::try_from(query.offset).map_or(rows.len(), |offset| offset.min(rows.len()));
    let end = offset.saturating_add(limit).min(rows.len());
    let mut out = Vec::with_capacity(end.saturating_sub(offset));
    for account in &rows[offset..end] {
        match user_row(&state.backend, account).await {
            Ok(row) => out.push(row),
            Err(response) => return *response,
        }
    }
    (StatusCode::OK, Json(out)).into_response()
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
    if let Some(role) = body.site_role.as_deref()
        && role != "user"
        && role != "admin"
    {
        return err(
            StatusCode::BAD_REQUEST,
            "invalid_site_role",
            "site role must be \"user\" or \"admin\"",
        );
    }
    let target = match state.backend.load_account(&uid).await {
        Err(_) => return internal_error(),
        Ok(Some(row)) => row,
        Ok(None) => {
            return err(StatusCode::NOT_FOUND, "user_not_found", "no such account");
        }
    };
    if target.uid == actor
        && (body.site_role.as_deref() == Some("user") || body.disabled == Some(true))
    {
        return err(
            StatusCode::BAD_REQUEST,
            "self_action_forbidden",
            "an admin cannot disable or demote themselves",
        );
    }
    if let Some(role) = body.site_role.as_deref()
        && role != target.site_role
    {
        if state
            .backend
            .set_site_role(&target.uid, role)
            .await
            .is_err()
        {
            return internal_error();
        }
        if AuditLog::append_audit(
            &state.backend,
            &audit_entry(&actor, "admin.set_role", &target.uid),
        )
        .await
        .is_err()
        {
            return internal_error();
        }
        tracing::info!(action = "admin.set_role", actor = %bakasync_domain::redact::redact("userId", &actor), target = %bakasync_domain::redact::redact("userId", &target.uid), "admin action");
    }
    if let Some(disabled) = body.disabled
        && disabled != target.disabled
    {
        if AdminBackend::set_disabled(&state.backend, &target.uid, disabled)
            .await
            .is_err()
        {
            return internal_error();
        }
        if AuditLog::append_audit(
            &state.backend,
            &audit_entry(
                &actor,
                if disabled {
                    "admin.disable"
                } else {
                    "admin.enable"
                },
                &target.uid,
            ),
        )
        .await
        .is_err()
        {
            return internal_error();
        }
        if disabled
            && let Err(response) =
                revoke_all_sessions(&state.backend, &state.sessions, &target.uid).await
        {
            return *response;
        }
        tracing::info!(action = if disabled { "admin.disable" } else { "admin.enable" }, actor = %bakasync_domain::redact::redact("userId", &actor), target = %bakasync_domain::redact::redact("userId", &target.uid), "admin action");
    }
    let updated = match state.backend.load_account(&target.uid).await {
        Err(_) => return internal_error(),
        Ok(Some(row)) => row,
        Ok(None) => target,
    };
    let row = match user_row(&state.backend, &updated).await {
        Ok(row) => row,
        Err(response) => return *response,
    };
    (StatusCode::OK, Json(row)).into_response()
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
