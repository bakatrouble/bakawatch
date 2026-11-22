//! Account-deletion endpoint DTOs (`DELETE /api/account`).

use serde::Deserialize;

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
