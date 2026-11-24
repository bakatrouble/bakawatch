//! API-owned settings ([`ApiArgs`]) and the arg bundle the `/api` router
//! builder reads ([`ApiConfig`]).
//!
//! The root crate merges every owning crate's settings into `ServeArgs`
//! (`src/config/loader.rs`); `main` lifts the three groups the API layer
//! needs into an [`ApiConfig`] and passes it down once.
//!
//! Environment names are the `[api]` TOML keys in upper case under the
//! `API__` prefix: `API__PUBLIC_DOMAIN`, `API__EMBED_FRAME_ANCESTORS`. In a
//! TOML file they are `[api] public_domain`, `embed_frame_ancestors`.

use bakawatch_auth::config::AuthArgs;
use bakawatch_media::config::MediaArgs;
use serde::Deserialize;

/// Domain and embedding settings for the HTTP surface.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ApiArgs {
    /// Public origin used for CORS, CSP frame-ancestors and the Secure
    /// cookie flag. Unset = localhost dev.
    pub public_domain: Option<String>,

    /// Extra origins allowed to embed rooms, space-separated.
    pub embed_frame_ancestors: Option<String>,
}

impl Default for ApiArgs {
    fn default() -> Self {
        Self {
            public_domain: None,
            embed_frame_ancestors: None,
        }
    }
}

/// The owning arg groups [`build_api_router`](crate::app::build_api_router)
/// reads, bundled so the builder keeps a small signature.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    /// `API__PUBLIC_DOMAIN` / `API__EMBED_FRAME_ANCESTORS`.
    pub api: ApiArgs,
    /// Local auth, anonymous access, and OIDC.
    pub auth: AuthArgs,
    /// SSRF allowlist and yt-dlp settings (media proxy and media check).
    pub media: MediaArgs,
}
