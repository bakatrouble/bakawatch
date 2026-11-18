//! Startup validation: error type for the cross-field rules.

/// Typed startup configuration error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A required variable is missing (an empty or whitespace-only
    /// `VALKEY_URL` is not a URL, so it reports `Missing`).
    #[error("missing required environment variable: {0}")]
    Missing(&'static str),
    /// A variable is present but cannot be used.
    #[error("invalid value for {key}: {value:?} ({reason})")]
    Invalid {
        key: &'static str,
        value: String,
        reason: &'static str,
    },
    /// Refusal rule from PLAN §5: OIDC off, local auth off, anonymous off
    /// means nobody could ever create rooms.
    #[error(
        "refusing to start: OIDC is not configured and LOCAL_AUTH_ENABLED=false \
         and ALLOW_ANONYMOUS=false, so nobody could create rooms"
    )]
    NoRoomCreators,
}
