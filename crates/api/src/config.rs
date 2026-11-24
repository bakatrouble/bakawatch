//! API-owned settings ([`ApiArgs`]) and the arg bundle the `/api` router
//! builder reads ([`ApiConfig`]).
//!
//! The root crate flattens every owning crate's clap group into
//! `ServeArgs`; `main` lifts the three groups the API layer needs into an
//! [`ApiConfig`] and passes it down once.

use bakawatch_auth::config::AuthArgs;
use bakawatch_media::config::MediaArgs;
use clap::Args;

/// Domain and embedding settings for the HTTP surface.
#[derive(Debug, Clone, Args)]
pub struct ApiArgs {
    #[arg(long, env = "PUBLIC_DOMAIN")]
    pub public_domain: Option<String>,

    #[arg(long, env = "EMBED_FRAME_ANCESTORS")]
    pub embed_frame_ancestors: Option<String>,
}

/// The owning arg groups [`build_api_router`](crate::app::build_api_router)
/// reads, bundled so the builder keeps a small signature.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    /// `PUBLIC_DOMAIN` / `EMBED_FRAME_ANCESTORS`.
    pub api: ApiArgs,
    /// Local auth, anonymous access, and OIDC.
    pub auth: AuthArgs,
    /// SSRF allowlist and yt-dlp settings (media proxy and media check).
    pub media: MediaArgs,
}
