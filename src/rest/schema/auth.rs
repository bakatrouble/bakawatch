//! Auth endpoint DTOs (`POST /api/auth/register`, `/api/auth/login`).

use serde::{Deserialize, Serialize};

/// Register request body.
/// @openapi
#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    /// 3–32 chars, `[a-zA-Z0-9_.-]`; unique case-insensitively.
    pub username: String,
    /// At least [`effective_password_min`](crate::auth::local::effective_password_min).
    pub password: String,
}

/// Login request body.
/// @openapi
#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    /// Matched case-insensitively.
    pub username: String,
    /// Checked with argon2id constant-time verify.
    pub password: String,
}

/// Success body for register (`201`) and login (`200`).
/// @openapi
#[derive(Debug, Serialize, Deserialize)]
pub struct AuthUser {
    /// The claimed `user:{uid}` id.
    pub uid: String,
    /// Username as registered (case preserved).
    pub username: String,
    /// Site role (`user` here; `admin` is set elsewhere, §2.10).
    #[serde(rename = "siteRole")]
    pub site_role: String,
}
