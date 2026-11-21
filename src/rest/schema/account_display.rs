//! Display-name endpoint DTOs (`POST /api/account/display-name`).

use serde::{Deserialize, Serialize};

/// Request body: `null` (or blank) clears back to the username.
/// @openapi
#[derive(Debug, Deserialize)]
pub struct DisplayNameRequest {
    /// Trimmed, max 64 chars, no control characters.
    #[serde(rename = "displayName", default)]
    pub display_name: Option<String>,
}

/// Success body: the stored name (`null` when cleared).
/// @openapi
#[derive(Debug, Serialize)]
pub struct DisplayNameResponse {
    /// Stored display name, `None` renders as `null`.
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
}
