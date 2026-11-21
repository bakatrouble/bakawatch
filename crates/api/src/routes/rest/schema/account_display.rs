//! Display-name endpoint DTOs (`POST /api/account/display-name`).

use serde::{Deserialize, Serialize};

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
