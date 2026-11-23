//! OIDC link endpoint DTOs (`GET`/`DELETE /api/auth/oidc/link`).

use serde::{Deserialize, Serialize};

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
