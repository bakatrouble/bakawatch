//! OIDC login endpoint DTOs (`GET /api/auth/oidc/*`).

use serde::Deserialize;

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
