//! Admin schemas.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::account::LoginMethod;
use crate::room::OwnerKind;
use crate::room::caller::SiteRole;

// Admin room listing DTOs (`GET /api/admin/rooms`).

/// One row of `GET /api/admin/rooms`: the room record projected to the list shape.
/// Times are RFC 3339 instants.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRoomRow {
    pub id: String,
    pub slug: String,
    #[serde(rename = "ownerId")]
    pub owner_id: String,
    /// Owner kind (`user` or `anonymous`). The enum lives in WS-owned
    /// `realtime::state` and carries no HTTP annotation, so the schema is
    /// written out here; it matches the lowercase wire values.
    /// @openapi { type: string, enum: [user, anonymous] }
    #[serde(rename = "ownerKind")]
    pub owner_kind: OwnerKind,
    #[serde(rename = "participantCount")]
    pub participant_count: usize,
    /// When the room was created.
    #[serde(rename = "createdAt", with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// When the room was last written durably.
    #[serde(rename = "updatedAt", with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// `GET /api/admin/rooms` response body.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRoomsResponse {
    /// Room rows for the page, sorted by slug.
    pub rooms: Vec<AdminRoomRow>,
    /// Rows across all pages.
    pub total: usize,
}

// Admin user endpoint DTOs (`GET`/`PATCH /api/admin/users`).

/// Default page size for `GET /api/admin/users`.
pub const ADMIN_LIST_DEFAULT_LIMIT: u64 = 50;
/// Maximum page size for `GET /api/admin/users`.
pub const ADMIN_LIST_MAX_LIMIT: u64 = 200;

/// One row of the admin user list and the PATCH response.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminUserRow {
    /// Account uid (`user:{uid}` suffix).
    pub id: String,
    /// Username as registered (case preserved).
    pub username: String,
    /// Site role (`user` or `admin`).
    /// @openapi { type: string, enum: [user, admin] }
    #[serde(rename = "siteRole")]
    pub site_role: SiteRole,
    /// Disabled accounts cannot log in.
    pub disabled: bool,
    /// Login methods (`local`, `oidc`).
    #[serde(rename = "loginMethods")]
    pub login_methods: Vec<LoginMethod>,
    /// Linked OIDC identities, one per link, with the time each was linked.
    pub identities: Vec<AdminIdentityLink>,
    /// When the account was created.
    #[serde(rename = "createdAt", with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// One linked OIDC identity of an account.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminIdentityLink {
    /// Identity provider id (the `provider` of the link).
    pub provider: String,
    /// When the identity was linked.
    #[serde(with = "time::serde::rfc3339")]
    pub linked_at: OffsetDateTime,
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
    /// `user` or `admin`; any other value is refused as an unprocessable body.
    /// @openapi { type: string, enum: [user, admin] }
    #[serde(rename = "siteRole", default)]
    pub site_role: Option<SiteRole>,
    /// `true` disables (revoking every session), `false` re-enables.
    #[serde(default)]
    pub disabled: Option<bool>,
}
