//! Admin user endpoint DTOs (`GET`/`PATCH /api/admin/users`, §2.10).

use serde::{Deserialize, Serialize};

/// Default page size for `GET /api/admin/users` (§2.2).
pub const ADMIN_LIST_DEFAULT_LIMIT: u64 = 50;
/// Maximum page size for `GET /api/admin/users` (§2.2).
pub const ADMIN_LIST_MAX_LIMIT: u64 = 200;

/// One row of the admin user list and the PATCH response.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

/// `GET /api/admin/users` pagination (`limit` default 50, max 200).
/// @openapi
#[derive(Debug, Deserialize)]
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
/// @openapi
#[derive(Debug, Deserialize)]
pub struct PatchUser {
    /// `user` or `admin`; anything else is `400 invalid_site_role`.
    #[serde(rename = "siteRole", default)]
    pub site_role: Option<String>,
    /// `true` disables (revoking every session), `false` re-enables.
    #[serde(default)]
    pub disabled: Option<bool>,
}
