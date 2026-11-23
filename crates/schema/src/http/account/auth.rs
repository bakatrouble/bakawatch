//! Auth endpoint DTOs (`POST /api/auth/register`, `POST /api/auth/login`).

use serde::{Deserialize, Serialize};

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
