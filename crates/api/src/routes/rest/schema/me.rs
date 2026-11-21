//! Identity endpoint DTOs (`GET /api/me`).

use serde::Serialize;

/// The logged-in user block of the response.
/// @openapi
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct MeUser {
    /// Account uid.
    pub id: String,
    /// Username as registered (case preserved).
    pub username: String,
    /// Optional display name (null when unset).
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
    /// Site role (`user` or `admin`, §2.10).
    #[serde(rename = "siteRole")]
    pub site_role: String,
}

/// `GET /api/me` response body.
/// @openapi
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct MeResponse {
    /// `None` for anonymous callers (including disabled accounts).
    pub user: Option<MeUser>,
    /// Login methods on the account (`["local"]`, `["oidc"]`, both, or
    /// `[]` for an OIDC-only user whose link predates the identities SET).
    #[serde(rename = "loginMethods")]
    pub login_methods: Vec<String>,
    /// `ALLOW_ANONYMOUS` for anonymous callers, `true` when logged in.
    #[serde(rename = "canCreateRooms")]
    pub can_create_rooms: bool,
    /// `false` for anonymous callers, `true` when logged in (§2.8).
    #[serde(rename = "canChooseSlug")]
    pub can_choose_slug: bool,
}
