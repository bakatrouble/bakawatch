//! Auth-owned settings ([`AuthArgs`]).
//!
//! Precedence, highest first: command-line flag, environment variable,
//! `.env` file, TOML file, the defaults in [`AuthArgs::default`]. The root
//! crate merges the layers (`src/config/loader.rs`) and flattens this struct
//! into `ServeArgs`; the API layer reads the fields it needs from here.
//!
//! Environment names are the `[auth]` TOML keys in upper case under the
//! `AUTH__` prefix: `AUTH__OIDC_ISSUER`, `AUTH__ALLOW_ANONYMOUS`, and so on.
//! In a TOML file they are `[auth] oidc_issuer`, `allow_anonymous`, and so
//! on.

use serde::Deserialize;

/// Local-login, anonymous-access, and OIDC settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AuthArgs {
    /// Local-account password minimum length, floor 8 (default 12, enforced
    /// by the root crate's validation).
    pub password_min_length: u32,

    /// Username + password accounts (default true).
    pub local_auth_enabled: bool,

    /// false = anonymous users can join but not create rooms (default true).
    pub allow_anonymous: bool,

    /// OIDC issuer URL (`AUTH__OIDC_ISSUER`).
    pub oidc_issuer: Option<String>,

    /// OIDC client id (`AUTH__OIDC_CLIENT_ID`).
    pub oidc_client_id: Option<String>,

    /// OIDC client secret (`AUTH__OIDC_CLIENT_SECRET`). Never printed: the
    /// startup summary and the source report redact it.
    pub oidc_client_secret: Option<String>,

    /// OIDC redirect URL (`AUTH__OIDC_REDIRECT_URL`).
    pub oidc_redirect_url: Option<String>,
}

impl Default for AuthArgs {
    fn default() -> Self {
        Self {
            password_min_length: 12,
            local_auth_enabled: true,
            allow_anonymous: true,
            oidc_issuer: None,
            oidc_client_id: None,
            oidc_client_secret: None,
            oidc_redirect_url: None,
        }
    }
}

impl AuthArgs {
    /// OIDC login is enabled only when all four `[auth] oidc_*` settings are
    /// set to non-empty values. A partial set leaves OIDC disabled (it is not
    /// a startup error); an empty value is not a configured URL or id.
    #[must_use]
    pub fn oidc_enabled(&self) -> bool {
        [
            self.oidc_issuer.as_deref(),
            self.oidc_client_id.as_deref(),
            self.oidc_client_secret.as_deref(),
            self.oidc_redirect_url.as_deref(),
        ]
        .iter()
        .all(|v| v.is_some_and(|s| !s.trim().is_empty()))
    }
}
