//! Admin user management (`PLAN.md` §2.2, §2.10):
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
//! admins gain no room rights here (§2.10).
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
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower_sessions::{Session, SessionStore};

use super::admin_store::{AdminBackend, audit_entry, revoke_all_sessions};
use crate::auth::accounts::StoredAccount;
use crate::auth::caller;
use crate::http_problem::problem_response;
use crate::storage::{AccountRepo, AuditLog};

/// Default page size for `GET /api/admin/users` (§2.2).
pub const ADMIN_LIST_DEFAULT_LIMIT: u64 = 50;
/// Maximum page size for `GET /api/admin/users` (§2.2).
pub const ADMIN_LIST_MAX_LIMIT: u64 = 200;

/// One row of the admin user list and the PATCH response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct AdminUserRow {
    /// Account uid (`user:{uid}` suffix).
    pub id: String,
    /// Username as registered (case preserved).
    pub username: String,
    /// Site role (`user` or `admin`, §2.10).
    #[serde(rename = "siteRole")]
    pub site_role: String,
    /// Disabled accounts cannot log in (§2.10).
    pub disabled: bool,
    /// Login methods (`local`, `oidc`).
    #[serde(rename = "loginMethods")]
    pub login_methods: Vec<String>,
    /// Unix seconds at creation, as stored.
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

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

/// `GET /api/admin/users` pagination (`limit` default 50, max 200).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ListQuery {
    /// Page size, clamped to [`ADMIN_LIST_MAX_LIMIT`].
    #[serde(default = "default_limit")]
    pub limit: u64,
    /// Rows to skip (past the end gives an empty list).
    #[serde(default)]
    pub offset: u64,
}

fn default_limit() -> u64 {
    ADMIN_LIST_DEFAULT_LIMIT
}

/// `PATCH /api/admin/users/{uid}` body: each present field is applied when
/// it differs; `{}` is a no-op returning the current row.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PatchUser {
    /// `user` or `admin`; anything else is `400 invalid_site_role`.
    #[serde(rename = "siteRole", default)]
    pub site_role: Option<String>,
    /// `true` disables (revoking every session), `false` re-enables.
    #[serde(default)]
    pub disabled: Option<bool>,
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

/// `GET /api/admin/users`: paginated admin-only user list.
#[utoipa::path(
    get,
    path = "/api/admin/users",
    params(
        ("limit" = u64, Query, description = "Page size, clamped to 200"),
        ("offset" = u64, Query, description = "Rows to skip")
    ),
    responses(
        (status = 200, description = "User rows", body = Vec<AdminUserRow>),
        (status = 401, description = "No session", body = serde_json::Value),
        (status = 403, description = "Admin role required", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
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
    let rows = match state.backend.list_accounts().await {
        Ok(rows) => rows,
        Err(_) => return internal_error(),
    };
    let limit = query.limit.min(ADMIN_LIST_MAX_LIMIT) as usize;
    let offset = (query.offset as usize).min(rows.len());
    let end = offset.saturating_add(limit).min(rows.len());
    let mut out = Vec::with_capacity(end.saturating_sub(offset));
    for account in &rows[offset..end] {
        match user_row(&state.backend, account).await {
            Ok(row) => out.push(row),
            Err(response) => return *response,
        }
    }
    (StatusCode::OK, Json(json!(out))).into_response()
}

/// `PATCH /api/admin/users/{uid}`: set the site role and/or the disabled
/// flag. Each actual change appends one `audit:admin` entry.
#[utoipa::path(
    patch,
    path = "/api/admin/users/{uid}",
    params(("uid" = String, Path, description = "Target account uid")),
    request_body = PatchUser,
    responses(
        (status = 200, description = "Updated row", body = AdminUserRow),
        (status = 400, description = "Bad site role or self demote/disable", body = serde_json::Value),
        (status = 401, description = "No session", body = serde_json::Value),
        (status = 403, description = "Admin role required", body = serde_json::Value),
        (status = 404, description = "Unknown account", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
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
        tracing::info!(action = "admin.set_role", actor = %crate::telemetry::redact("userId", &actor), target = %crate::telemetry::redact("userId", &target.uid), "admin action");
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
        tracing::info!(action = if disabled { "admin.disable" } else { "admin.enable" }, actor = %crate::telemetry::redact("userId", &actor), target = %crate::telemetry::redact("userId", &target.uid), "admin action");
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
    (StatusCode::OK, Json(json!(row))).into_response()
}

/// Routes for the two admin endpoints. The caller wraps the merged app in
/// the [`session_layer`](crate::auth::sessions::session_layer) middleware.
pub fn router<A, T>(state: AdminState<A, T>) -> Router
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/admin/users", get(list_users::<A, T>))
        .route("/api/admin/users/{uid}", patch(patch_user::<A, T>))
        .with_state(state)
}
