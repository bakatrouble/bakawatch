//! Serve settings: the clap groups each crate owns, plus the cross-field
//! rules and the startup summary.
//!
//! [`ServeArgs`] flattens one clap group per owning crate
//! ([`StoreArgs`], [`MediaArgs`], [`RealtimeArgs`], [`AuthArgs`],
//! [`TelemetryArgs`], [`ApiArgs`]); each crate keeps its own env names,
//! defaults, and derived helpers. Precedence is flag > env > default. Long
//! flags are the kebab-case form of the env names (e.g.
//! `--ytdlp-max-concurrent` for `YTDLP_MAX_CONCURRENT`). Numeric bounds are
//! enforced by clap ranged parsers; the cross-field rules live in
//! [`ServeArgs::validate`].
//!
//! Default clap behavior for empty env values: an empty value goes to the
//! value parser. Numbers and booleans then fail to parse (exit code 2).
//! Optional strings become `Some("")`; an empty `VALKEY_URL` is reported
//! as missing by [`ServeArgs::validate`], and empty `OIDC_*` values count
//! as unset in [`AuthArgs::oidc_enabled`]. Everything else keeps clap's
//! value as-is.
//!
//! `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` are read uppercase-only via clap's
//! `env`. Lowercase spellings are not read here; reqwest's
//! `Proxy::from_environment` already honors both cases at the HTTP client
//! layer.
//!
//! Call `dotenvy::dotenv()` before `Cli::parse` so a local `.env` file is
//! honored.

use bakawatch_api::config::ApiArgs;
use bakawatch_auth::config::AuthArgs;
use bakawatch_media::config::MediaArgs;
use bakawatch_realtime::config::RealtimeArgs;
use bakawatch_store::config::StoreArgs;
use bakawatch_telemetry::config::TelemetryArgs;
use clap::Args;

/// Settings for `serve` (and the top-level flags when no subcommand is given).
#[derive(Debug, Clone, Args)]
pub struct ServeArgs {
    #[arg(long, env = "PORT", default_value = "3000")]
    pub port: u16,

    /// Valkey and the SQL metadata database.
    #[command(flatten)]
    pub store: StoreArgs,

    /// yt-dlp, the egress proxy, and the SSRF allowlist.
    #[command(flatten)]
    pub media: MediaArgs,

    /// Temporary-room sweep and room limits.
    #[command(flatten)]
    pub realtime: RealtimeArgs,

    /// Local auth, anonymous access, and OIDC.
    #[command(flatten)]
    pub auth: AuthArgs,

    /// OTLP exporter, service name, and log filter.
    #[command(flatten)]
    pub telemetry: TelemetryArgs,

    /// Public domain and embed settings.
    #[command(flatten)]
    pub api: ApiArgs,
}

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
    /// Refusal rule: OIDC off, local auth off, anonymous off
    /// means nobody could ever create rooms.
    #[error(
        "refusing to start: OIDC is not configured and LOCAL_AUTH_ENABLED=false \
         and ALLOW_ANONYMOUS=false, so nobody could create rooms"
    )]
    NoRoomCreators,
}

impl ServeArgs {
    /// `VALKEY_URL` with any `user:pass@` credentials redacted.
    #[must_use]
    pub fn redacted_valkey_url(&self) -> String {
        match self.store.valkey_url.as_deref() {
            None => "<missing>".to_owned(),
            Some(url) => match url.split_once("://") {
                Some((scheme, rest)) => match rest.rsplit_once('@') {
                    Some((_, host)) => format!("{scheme}://***@{host}"),
                    None => url.to_owned(),
                },
                None => "***".to_owned(),
            },
        }
    }

    /// One-line, non-secret summary for startup logs. Never includes
    /// `OIDC_CLIENT_SECRET` or URL credentials (Valkey/proxy URLs may carry
    /// `user:pass@`; proxy values are reported as set/unset only).
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "port={} valkey={} public_domain={:?} ytdlp_bin={:?} ytdlp_max_concurrent={} \
             ytdlp_timeout_ms={} youtube_caption_enrich={} youtube_iframe_default={} \
             room_limits=({}/{}/{}) playlist_import_max_items={} password_min_length={} valkey_op_timeout_ms={} temp_room_sweep_interval_secs={} \
             proxy_allow_private_hosts={:?} proxy={{http:{},https:{},no_proxy:{}}} \
             oidc_enabled={} local_auth_enabled={} allow_anonymous={} otel={{endpoint_set:{},service:{:?}}} log_filter={:?}",
            self.port,
            self.redacted_valkey_url(),
            self.api.public_domain,
            self.media.ytdlp_bin,
            self.media.ytdlp_max_concurrent,
            self.media.ytdlp_timeout_ms,
            self.realtime.youtube_caption_enrich,
            self.realtime.youtube_iframe_default,
            self.realtime.room_participants_limit,
            self.realtime.room_playlist_limit,
            self.realtime.room_action_log_limit,
            self.realtime.playlist_import_max_items,
            self.auth.password_min_length,
            self.store.valkey_op_timeout_ms,
            self.realtime.temp_room_sweep_interval_secs,
            self.media.proxy_allow_private_hosts_normalized(),
            self.media.http_proxy.is_some(),
            self.media.https_proxy.is_some(),
            self.media.no_proxy.is_some(),
            self.auth.oidc_enabled(),
            self.auth.local_auth_enabled,
            self.auth.allow_anonymous,
            self.telemetry.otlp_endpoint().is_some(),
            self.telemetry.otel_service_name,
            self.telemetry.log_directive(),
        )
    }

    /// Cross-field rules that clap ranges cannot express.
    pub fn validate(&self) -> Result<(), ConfigError> {
        // Required, but enforced here (not by clap) so `admin create` and
        // `--help` work without any serve env set. An empty value is not a
        // URL, so it reports the same `Missing` as an absent one.
        let valkey_url = self
            .store
            .valkey_url
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or(ConfigError::Missing("VALKEY_URL"))?;
        if !valkey_url.starts_with("redis://") && !valkey_url.starts_with("rediss://") {
            return Err(ConfigError::Invalid {
                key: "VALKEY_URL",
                value: valkey_url.to_owned(),
                reason: "must start with redis:// or rediss://",
            });
        }
        // SQLite by default; Postgres for postgres URLs.
        let database_url = self.store.database_url.trim();
        if database_url.is_empty() {
            return Err(ConfigError::Invalid {
                key: "DATABASE_URL",
                value: String::new(),
                reason: "must not be empty",
            });
        }
        if !database_url.starts_with("sqlite:") && !database_url.starts_with("postgres://") {
            return Err(ConfigError::Invalid {
                key: "DATABASE_URL",
                value: database_url.to_owned(),
                reason: "only sqlite: and postgres:// URLs are supported",
            });
        }
        if !self.auth.oidc_enabled() && !self.auth.local_auth_enabled && !self.auth.allow_anonymous
        {
            return Err(ConfigError::NoRoomCreators);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
