//! OIDC link endpoint DTOs (`GET`/`DELETE /api/auth/oidc/link`).

use serde::Deserialize;

/// Provider selector for `DELETE /api/auth/oidc/link`: `?provider=` or a
/// `{"provider": ...}` JSON body. Defaults to `oidc`.
/// @openapi
#[derive(Debug, Deserialize)]
pub struct ProviderSelect {
    pub provider: Option<String>,
}
