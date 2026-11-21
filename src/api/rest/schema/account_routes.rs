//! Account-password endpoint DTOs (`POST /api/account/password`).

use serde::Deserialize;

/// `POST /api/account/password` request body (camelCase, §2.10).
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
