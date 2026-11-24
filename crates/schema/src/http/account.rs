//! Account schemas.

use serde::{Deserialize, Serialize};

// Auth endpoint DTOs (`POST /api/auth/register`, `POST /api/auth/login`).

/// Shared credentials body for register and login.
/// The two endpoints validate identically; one struct covers both.
/// @openapi
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Credentials {
    /// 3–32 chars, `[a-zA-Z0-9_.-]`; matched case-insensitively.
    pub username: String,
    /// At least [`effective_password_min`](bakawatch_auth::local::effective_password_min).
    pub password: String,
}

/// Register request body: the shared [`Credentials`].
pub type RegisterRequest = Credentials;

/// Login request body: the shared [`Credentials`].
pub type LoginRequest = Credentials;

/// Success body for register (`201`) and login (`200`).
/// @openapi
#[derive(Debug, Serialize, Deserialize)]
pub struct AuthUser {
    /// The claimed `user:{uid}` id.
    pub uid: String,
    /// Username as registered (case preserved).
    pub username: String,
    /// Site role (`user` here; `admin` is set elsewhere).
    #[serde(rename = "siteRole")]
    pub site_role: String,
}

/// Success body for `POST /api/auth/logout`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LogoutResponse {
    /// Always `true` when logout succeeds.
    pub ok: bool,
}

// Account-deletion endpoint DTOs (`DELETE /api/account`).

/// Request body for `DELETE /api/account`.
/// @openapi
#[derive(Debug, Deserialize)]
pub struct DeleteAccountRequest {
    /// Current password (local accounts with a password).
    #[serde(rename = "currentPassword", default)]
    pub current_password: Option<String>,
    /// Typed username confirmation (OIDC-only accounts).
    #[serde(rename = "typedUsername", default)]
    pub typed_username: Option<String>,
}

/// Success body for `DELETE /api/account`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeleteAccountResponse {
    /// Always `true` when the account is deleted.
    pub ok: bool,
}

// Display-name endpoint DTOs (`POST /api/account/display-name`).

/// Shared display-name body: request and response carry the same optional
/// `displayName`. `None` (or blank on the way in) clears back to the username.
/// @openapi
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DisplayNameBody {
    /// Trimmed, max 64 chars, no control characters; `None` renders as `null`.
    #[serde(rename = "displayName", default)]
    pub display_name: Option<String>,
}

/// Request body: `null` (or blank) clears back to the username.
pub type DisplayNameRequest = DisplayNameBody;

/// Success body: the stored name (`null` when cleared).
pub type DisplayNameResponse = DisplayNameBody;

// Identity endpoint DTOs (`GET /api/me`).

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
    /// Site role (`user` or `admin`).
    #[serde(rename = "siteRole")]
    pub site_role: String,
}

/// `GET /api/auth/policy` response body: the rules the server applies to
/// local accounts, so clients can validate the same way.
/// @openapi
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct AuthPolicy {
    /// Shortest password the server accepts for local accounts: the configured
    /// `AUTH__PASSWORD_MIN_LENGTH`, raised to at least 8.
    #[serde(rename = "passwordMinLength")]
    pub password_min_length: u32,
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
    /// `false` for anonymous callers, `true` when logged in.
    #[serde(rename = "canChooseSlug")]
    pub can_choose_slug: bool,
}

// OIDC login endpoint DTOs (`GET /api/auth/oidc/*`).

/// Callback query: either `code` + `state`, or an IdP-side `error`.
/// @openapi
#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    /// Authorization code on success.
    pub code: Option<String>,
    /// Must equal the pending login's `state`.
    pub state: Option<String>,
    /// IdP-side failure (e.g. `access_denied`).
    pub error: Option<String>,
}

// OIDC link endpoint DTOs (`GET`/`DELETE /api/auth/oidc/link`).

/// Provider selector for `DELETE /api/auth/oidc/link`: `?provider=` or a
/// `{"provider": ...}` JSON body. Defaults to `oidc`.
/// @openapi
#[derive(Debug, Deserialize)]
pub struct ProviderSelect {
    pub provider: Option<String>,
}

/// Success body for `DELETE /api/auth/oidc/link`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct UnlinkResponse {
    /// Always `true` when the identity is unlinked.
    pub ok: bool,
}

// Account-password endpoint DTOs (`POST /api/account/password`).

/// `POST /api/account/password` request body (camelCase).
/// @openapi
#[derive(Debug, Deserialize)]
pub struct PasswordRequest {
    /// Required when the account already has a password hash.
    #[serde(rename = "currentPassword", default)]
    pub current_password: Option<String>,
    /// Must reach the configured minimum (floor 8).
    #[serde(rename = "newPassword")]
    pub new_password: String,
}
