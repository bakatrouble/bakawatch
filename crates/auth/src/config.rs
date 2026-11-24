//! Auth-owned settings, as one clap group (`AuthArgs`).
//!
//! Precedence is flag > env > default. The root crate flattens this group
//! into `ServeArgs`; the API layer reads the fields it needs from here.

use clap::Args;

/// Local-login, anonymous-access, and OIDC settings.
#[derive(Debug, Clone, Args)]
pub struct AuthArgs {
    #[arg(long, env = "PASSWORD_MIN_LENGTH", default_value = "12",
        value_parser = clap::value_parser!(u32).range(8..))]
    pub password_min_length: u32,

    #[arg(long, env = "LOCAL_AUTH_ENABLED", default_value = "true", default_missing_value = "true", num_args = 0..=1)]
    pub local_auth_enabled: bool,

    #[arg(long, env = "ALLOW_ANONYMOUS", default_value = "true", default_missing_value = "true", num_args = 0..=1)]
    pub allow_anonymous: bool,

    #[arg(long, env = "OIDC_ISSUER")]
    pub oidc_issuer: Option<String>,

    #[arg(long, env = "OIDC_CLIENT_ID")]
    pub oidc_client_id: Option<String>,

    #[arg(long, env = "OIDC_CLIENT_SECRET")]
    pub oidc_client_secret: Option<String>,

    #[arg(long, env = "OIDC_REDIRECT_URL")]
    pub oidc_redirect_url: Option<String>,
}

impl AuthArgs {
    /// OIDC login is enabled only when all four `OIDC_*` variables are set
    /// to non-empty values. A partial set leaves OIDC disabled (it is not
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
