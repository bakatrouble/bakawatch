//! Room endpoint DTOs (`DELETE /api/rooms/{id}`).

use serde::Deserialize;

/// `DELETE /api/rooms/{id}` JSON body. Anonymous owners pass their
/// browser-kept pair; logged-in callers only need `confirm`.
/// @openapi
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRequest {
    /// Must equal the room slug exactly.
    pub confirm: String,
    /// Anonymous owner id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous owner secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}
