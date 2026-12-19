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
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_telemetry::config::TelemetryArgs;
use serde::Deserialize;

/// Domain and embedding settings for the HTTP surface.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ApiArgs {
    /// Public origin used for CORS, CSP frame-ancestors and the Secure
    /// cookie flag. Unset = localhost dev.
    pub public_domain: Option<String>,

    /// Extra origins allowed to embed rooms, space-separated.
    pub embed_frame_ancestors: Option<String>,

    /// Reverse proxies whose `X-Forwarded-For` is trusted, as CIDR entries
    /// (`API__TRUSTED_PROXIES`, comma-separated). Empty trusts no proxy: the
    /// socket peer is the client.
    pub trusted_proxies: Vec<String>,
}

impl ApiArgs {
    /// The client-IP resolver for `trusted_proxies`.
    ///
    /// # Errors
    /// The first entry that is neither a CIDR nor an IP address, as text.
    pub fn client_ip(&self) -> Result<ClientIpExtractor, String> {
        ClientIpExtractor::from_cidrs(&self.trusted_proxies)
            .map_err(|err| format!("entry is not a CIDR (like 10.0.0.0/8) or an IP address: {err}"))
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
    /// Sentry settings the browser reads from `GET /api/telemetry`.
    pub telemetry: TelemetryArgs,
}
