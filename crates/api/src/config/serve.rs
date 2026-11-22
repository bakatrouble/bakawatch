//! Serve-side settings: every PLAN §5 variable as a clap field.
//!
//! Precedence is flag > env > default. Long flags are the kebab-case form of
//! the env names (e.g. `--ytdlp-max-concurrent` for `YTDLP_MAX_CONCURRENT`).
//! Numeric bounds are enforced by clap ranged parsers; the cross-field rules
//! live in [`ServeConfig::validate`] (see `validate.rs`).

use clap::Args;

use super::cli::parse_bool_strict;
use super::uptrace::{DsnInput, UPTRACE_DSN_HEADER, UptraceDsn};
use super::validate::ConfigError;

/// Full OTLP/HTTP URL for one signal. A programmatic exporter endpoint is
/// used verbatim, so the signal path must be appended here.
#[must_use]
pub fn otlp_signal_url(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

/// Settings for `serve` (and the top-level flags when no subcommand is given).
#[allow(clippy::struct_excessive_bools)] // clap CLI surface: one flag per field by design; grouping would churn every call site.
#[derive(Debug, Clone, Args)]
pub struct ServeConfig {
    #[arg(long, env = "PORT", default_value = "3000")]
    pub port: u16,

    /// Valkey URL. Required: enforced in validation (not by clap) so
    /// `admin create` and `--help` work without any serve env set. Must
    /// start with `redis://` or `rediss://`.
    #[arg(long, env = "VALKEY_URL")]
    pub valkey_url: Option<String>,

    /// SQL metadata database URL (SYNC-163 SQLite, SYNC-165 Postgres):
    /// `sqlite://data/bakasync.db` by default (relative to the server
    /// working directory, created with its parent dirs on first start),
    /// or any `postgres://` URL. Accounts, identities, the room registry,
    /// and the audit log live here; sessions, room state, presence, and
    /// everything else stay in Valkey. Other schemes are rejected.
    #[arg(
        long,
        env = "DATABASE_URL",
        default_value = "sqlite://data/bakasync.db"
    )]
    pub database_url: String,

    #[arg(long, env = "PUBLIC_DOMAIN")]
    pub public_domain: Option<String>,

    #[arg(long, env = "EMBED_FRAME_ANCESTORS")]
    pub embed_frame_ancestors: Option<String>,

    #[arg(long, env = "YTDLP_BIN", default_value = "yt-dlp")]
    pub ytdlp_bin: String,

    #[arg(long, env = "YTDLP_MAX_CONCURRENT", default_value = "2",
        value_parser = clap::value_parser!(u32).range(1..))]
    pub ytdlp_max_concurrent: u32,

    #[arg(long, env = "YTDLP_TIMEOUT_MS", default_value = "30000",
        value_parser = clap::value_parser!(u64).range(1000..=120000))]
    pub ytdlp_timeout_ms: u64,

    /// Per-operation Valkey bound in ms (SYNC-114): a stalled server fails
    /// the one call instead of stalling every handler awaiting Valkey.
    #[arg(long, env = "VALKEY_OP_TIMEOUT_MS", default_value = "2000",
        value_parser = clap::value_parser!(u64).range(1..=60000))]
    pub valkey_op_timeout_ms: u64,

    /// Temporary-room sweep interval in seconds (SYNC-160): how often the
    /// server deletes random-slug rooms empty for 24 h. Default 600 (10 min).
    #[arg(long, env = "TEMP_ROOM_SWEEP_INTERVAL_SECS", default_value = "600",
        value_parser = clap::value_parser!(u64).range(60..=86400))]
    pub temp_room_sweep_interval_secs: u64,

    #[arg(long, env = "YOUTUBE_CAPTION_ENRICH", default_value = "false", default_missing_value = "true", num_args = 0..=1,
        value_parser = parse_bool_strict)]
    pub youtube_caption_enrich: bool,

    /// Global default for YouTube IFrame playback (SYNC-115): when true,
    /// rooms play YouTube items through the official IFrame Player API
    /// instead of the proxy/HLS path. A per-room `youtubeIframe` override
    /// (owner-set over WS) wins when present; the effective value rides in
    /// `room:snapshot`.
    #[arg(long, env = "YOUTUBE_IFRAME_DEFAULT", default_value = "false", default_missing_value = "true", num_args = 0..=1,
        value_parser = parse_bool_strict)]
    pub youtube_iframe_default: bool,

    #[arg(long, env = "ROOM_PARTICIPANTS_LIMIT", default_value = "100",
        value_parser = clap::value_parser!(u32).range(1..=100))]
    pub room_participants_limit: u32,

    #[arg(long, env = "ROOM_PLAYLIST_LIMIT", default_value = "50",
        value_parser = clap::value_parser!(u32).range(1..=200))]
    pub room_playlist_limit: u32,

    #[arg(long, env = "ROOM_ACTION_LOG_LIMIT", default_value = "500",
        value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub room_action_log_limit: u32,

    #[arg(long, env = "PLAYLIST_IMPORT_MAX_ITEMS", default_value = "50")]
    pub playlist_import_max_items: u32,

    #[arg(long, env = "PASSWORD_MIN_LENGTH", default_value = "12",
        value_parser = clap::value_parser!(u32).range(8..))]
    pub password_min_length: u32,

    /// Private hosts exempt from the SSRF block (comma-separated).
    #[arg(long, env = "PROXY_ALLOW_PRIVATE_HOSTS", value_delimiter = ',')]
    pub proxy_allow_private_hosts: Vec<String>,

    /// Egress proxy for media fetches; also passed to yt-dlp. Never OIDC.
    /// Uppercase only; reqwest's `Proxy::from_environment` already honors
    /// the lowercase spellings at the HTTP client layer.
    #[arg(long, env = "HTTP_PROXY")]
    pub http_proxy: Option<String>,

    #[arg(long, env = "HTTPS_PROXY")]
    pub https_proxy: Option<String>,

    #[arg(long, env = "NO_PROXY")]
    pub no_proxy: Option<String>,

    #[arg(long, env = "OIDC_ISSUER")]
    pub oidc_issuer: Option<String>,

    #[arg(long, env = "OIDC_CLIENT_ID")]
    pub oidc_client_id: Option<String>,

    #[arg(long, env = "OIDC_CLIENT_SECRET")]
    pub oidc_client_secret: Option<String>,

    #[arg(long, env = "OIDC_REDIRECT_URL")]
    pub oidc_redirect_url: Option<String>,

    #[arg(long, env = "LOCAL_AUTH_ENABLED", default_value = "true", default_missing_value = "true", num_args = 0..=1,
        value_parser = parse_bool_strict)]
    pub local_auth_enabled: bool,

    #[arg(long, env = "ALLOW_ANONYMOUS", default_value = "true", default_missing_value = "true", num_args = 0..=1,
        value_parser = parse_bool_strict)]
    pub allow_anonymous: bool,

    /// OTLP/HTTP collector base URL (SYNC-100). Telemetry is OFF when unset
    /// or empty: no exporter, no panic, no network. Example:
    /// `http://alloy:4318`.
    #[arg(long, env = "OTEL_EXPORTER_OTLP_ENDPOINT")]
    pub otel_exporter_otlp_endpoint: Option<String>,

    /// `service.name` resource attribute for exported telemetry.
    #[arg(long, env = "OTEL_SERVICE_NAME", default_value = "bakasync")]
    pub otel_service_name: String,

    /// Uptrace DSN (`UPTRACE_DSN`). When set it replaces the endpoint above:
    /// the OTLP base URL comes from the DSN and the DSN is sent in the
    /// `uptrace-dsn` header. Blank counts as unset; a malformed value stops
    /// startup in [`ServeConfig::validate`].
    #[arg(long, env = "UPTRACE_DSN")]
    pub uptrace_dsn: Option<DsnInput>,

    /// Log filter (tracing `EnvFilter` syntax, default `info`). Applied to
    /// both stdout and the OTel log/span layers. Verbose backend tracing:
    /// `info,bakasync=debug` (decision points), `info,bakasync=trace`
    /// (also per-frame relay ticks, off by default).
    #[arg(long, env = "BAKASYNC_LOG", default_value = "info")]
    pub log_filter: String,
}

impl ServeConfig {
    /// Trim whitespace and drop empty entries of the allowlist. This is a
    /// real rule for the list's element type: clap splits on commas but
    /// keeps the raw entries.
    pub fn normalize(&mut self) {
        self.proxy_allow_private_hosts = std::mem::take(&mut self.proxy_allow_private_hosts)
            .into_iter()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty())
            .collect();
    }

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

    /// OTLP collector base URL, trimmed. `None` when unset or blank:
    /// telemetry stays OFF (no exporter, no network).
    #[must_use]
    pub fn otlp_endpoint(&self) -> Option<String> {
        if self.uptrace_input().is_some() {
            return self.uptrace().map(|dsn| dsn.endpoint().to_owned());
        }
        self.otel_exporter_otlp_endpoint
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    }

    /// Headers for every OTLP request: `uptrace-dsn` when Uptrace is set.
    #[must_use]
    pub fn otlp_headers(&self) -> Vec<(String, String)> {
        self.uptrace()
            .map(|dsn| (UPTRACE_DSN_HEADER.to_owned(), dsn.dsn().to_owned()))
            .into_iter()
            .collect()
    }

    /// `UPTRACE_DSN` as typed, or `None` when unset or blank.
    fn uptrace_input(&self) -> Option<&DsnInput> {
        self.uptrace_dsn
            .as_ref()
            .filter(|raw| !raw.0.trim().is_empty())
    }

    /// Parsed Uptrace DSN; `None` when unset or malformed.
    #[must_use]
    pub fn uptrace(&self) -> Option<UptraceDsn> {
        self.uptrace_input()
            .and_then(|raw| raw.0.parse::<UptraceDsn>().ok())
    }

    /// Telemetry is enabled only when a collector endpoint is configured.
    #[must_use]
    pub fn otlp_enabled(&self) -> bool {
        self.otlp_endpoint().is_some()
    }

    /// Log filter as configured (`BAKASYNC_LOG`, default `info`).
    #[must_use]
    pub fn log_directive(&self) -> &str {
        let directive = self.log_filter.trim();
        if directive.is_empty() {
            "info"
        } else {
            directive
        }
    }

    /// Parse [`Self::log_directive`] as a tracing `EnvFilter`, falling back
    /// to `info` on syntax errors (fail-open logging, never a startup panic).
    #[must_use]
    pub fn parse_log_filter(&self) -> tracing_subscriber::EnvFilter {
        self.log_directive()
            .parse()
            .unwrap_or_else(|_| "info".into())
    }

    /// `DATABASE_URL` trimmed (always present: clap fills the default).
    #[must_use]
    pub fn database_url_resolved(&self) -> String {
        self.database_url.trim().to_owned()
    }

    /// `VALKEY_URL` with any `user:pass@` credentials redacted.
    #[must_use]
    pub fn redacted_valkey_url(&self) -> String {
        match self.valkey_url.as_deref() {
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
            self.public_domain,
            self.ytdlp_bin,
            self.ytdlp_max_concurrent,
            self.ytdlp_timeout_ms,
            self.youtube_caption_enrich,
            self.youtube_iframe_default,
            self.room_participants_limit,
            self.room_playlist_limit,
            self.room_action_log_limit,
            self.playlist_import_max_items,
            self.password_min_length,
            self.valkey_op_timeout_ms,
            self.temp_room_sweep_interval_secs,
            self.proxy_allow_private_hosts,
            self.http_proxy.is_some(),
            self.https_proxy.is_some(),
            self.no_proxy.is_some(),
            self.oidc_enabled(),
            self.local_auth_enabled,
            self.allow_anonymous,
            self.otlp_enabled(),
            self.otel_service_name,
            self.log_directive(),
        )
    }

    /// Cross-field rules that clap ranges cannot express (PLAN §5).
    pub fn validate(&self) -> Result<(), ConfigError> {
        // Required, but enforced here (not by clap) so `admin create` and
        // `--help` work without any serve env set. An empty value is not a
        // URL, so it reports the same `Missing` as an absent one.
        let valkey_url = self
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
        // SQLite by default; Postgres since SYNC-165.
        let database_url = self.database_url.trim();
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
        if self.uptrace_input().is_some() && self.uptrace().is_none() {
            return Err(ConfigError::Invalid {
                key: "UPTRACE_DSN",
                value: "[redacted]".to_owned(),
                reason: "expected https://<token>@<host>[:port][?grpc=port]",
            });
        }
        if !self.oidc_enabled() && !self.local_auth_enabled && !self.allow_anonymous {
            return Err(ConfigError::NoRoomCreators);
        }
        Ok(())
    }
}
