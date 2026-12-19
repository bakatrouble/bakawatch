//! The clap surface: serve flags only, plus the two file selectors.
//!
//! Every flag is optional here on purpose. A clap default would look like a
//! flag the user passed and would outrank the environment in the layered
//! loader, so the defaults live in each crate's `Default` impl instead and
//! the flags are handed to [`rune_config::CliOverrides`] one by one. Flag
//! names, flag help, and defaults are unchanged from the pre-rename
//! parsing.

use std::path::PathBuf;

use clap::Args;
use rune_config::{CliOverrides, Value};

use crate::config::loader::settings_from_overrides;

/// Serve settings as flags (`bakawatch [serve] --port 3000`).
// The CLI has one boolean flag per boolean setting; grouping them into
// sub-structs would only hide the command line from `--help`.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent CLI switch"
)]
#[derive(Debug, Clone, Args)]
pub struct ServeFlags {
    /// TOML config file, read as the lowest file layer. Also
    /// `BAKAWATCH_CONFIG`. No file is read when neither is given.
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// `.env` file, read only above the TOML file. Also
    /// `BAKAWATCH_ENV_FILE`. Production should never pass one.
    #[arg(long, value_name = "PATH")]
    pub env_file: Option<PathBuf>,

    /// Port the server listens on (default 3000).
    #[arg(long)]
    pub port: Option<u16>,

    /// Valkey URL (`STORE__VALKEY_URL`). Required; must start with
    /// `redis://` or `rediss://`.
    #[arg(long)]
    pub valkey_url: Option<String>,

    /// Per-operation Valkey bound in ms (`STORE__VALKEY_OP_TIMEOUT_MS`,
    /// default 2000, 1..=60000).
    #[arg(long)]
    pub valkey_op_timeout_ms: Option<u64>,

    /// SQL metadata database URL (`STORE__DATABASE_URL`, default
    /// `sqlite://data/bakawatch.db`; `sqlite:` or `postgres://`).
    #[arg(long)]
    pub database_url: Option<String>,

    /// Path to the pinned yt-dlp binary (`MEDIA__YTDLP_BIN`, default
    /// `yt-dlp`).
    #[arg(long)]
    pub ytdlp_bin: Option<String>,

    /// Max concurrent yt-dlp extractions (`MEDIA__YTDLP_MAX_CONCURRENT`,
    /// default 2).
    #[arg(long)]
    pub ytdlp_max_concurrent: Option<u32>,

    /// yt-dlp extraction timeout in ms (`MEDIA__YTDLP_TIMEOUT_MS`, default
    /// 30000, 1000..=120000).
    #[arg(long)]
    pub ytdlp_timeout_ms: Option<u64>,

    /// Loopback address for the in-process egress CONNECT proxy
    /// (`MEDIA__EGRESS_LISTEN`, default `127.0.0.1:0`).
    #[arg(long)]
    pub egress_listen: Option<String>,

    /// Upstream proxy the egress forwards CONNECT tunnels to
    /// (`MEDIA__HTTP_PROXY`).
    #[arg(long)]
    pub http_proxy: Option<String>,

    /// Egress proxy for HTTPS media fetches (`MEDIA__HTTPS_PROXY`).
    #[arg(long)]
    pub https_proxy: Option<String>,

    /// Hosts that bypass the egress proxy (`MEDIA__NO_PROXY`).
    #[arg(long)]
    pub no_proxy: Option<String>,

    /// Private hosts exempt from the SSRF block, comma-separated
    /// (`MEDIA__PROXY_ALLOW_PRIVATE_HOSTS`).
    #[arg(long, value_delimiter = ',')]
    pub proxy_allow_private_hosts: Vec<String>,

    /// Temporary-room sweep interval in seconds
    /// (`REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS`, default 600, 60..=86400).
    #[arg(long)]
    pub temp_room_sweep_interval_secs: Option<u64>,

    /// Play YouTube items through the official IFrame Player API by default
    /// (`REALTIME__YOUTUBE_IFRAME_DEFAULT`, default false).
    #[arg(long, num_args = 0..=1, default_missing_value = "true")]
    pub youtube_iframe_default: Option<bool>,

    /// Cap on participants per room (`REALTIME__ROOM_PARTICIPANTS_LIMIT`,
    /// default 100, 1..=100).
    #[arg(long)]
    pub room_participants_limit: Option<u32>,

    /// Cap on playlist items per room (`REALTIME__ROOM_PLAYLIST_LIMIT`,
    /// default 50, 1..=200).
    #[arg(long)]
    pub room_playlist_limit: Option<u32>,

    /// Cap on the room action log (`REALTIME__ROOM_ACTION_LOG_LIMIT`,
    /// default 500, 1..=1000).
    #[arg(long)]
    pub room_action_log_limit: Option<u32>,

    /// Max playlist-import entries enumerated per preview
    /// (`REALTIME__PLAYLIST_IMPORT_MAX_ITEMS`, default 50).
    #[arg(long)]
    pub playlist_import_max_items: Option<u32>,

    /// Minimum ms between the starts of two lazy playlist resolves, across
    /// all rooms (`REALTIME__RESOLVE_QUEUE_DELAY_MS`, default 5000, 0..=60000).
    #[arg(long)]
    pub resolve_queue_delay_ms: Option<u64>,

    /// Local-account password minimum length
    /// (`AUTH__PASSWORD_MIN_LENGTH`, default 12, at least 8).
    #[arg(long)]
    pub password_min_length: Option<u32>,

    /// Username + password accounts (`AUTH__LOCAL_AUTH_ENABLED`, default
    /// true).
    #[arg(long, num_args = 0..=1, default_missing_value = "true")]
    pub local_auth_enabled: Option<bool>,

    /// Anonymous users may create rooms (`AUTH__ALLOW_ANONYMOUS`, default
    /// true).
    #[arg(long, num_args = 0..=1, default_missing_value = "true")]
    pub allow_anonymous: Option<bool>,

    /// OIDC issuer URL (`AUTH__OIDC_ISSUER`).
    #[arg(long)]
    pub oidc_issuer: Option<String>,

    /// OIDC client id (`AUTH__OIDC_CLIENT_ID`).
    #[arg(long)]
    pub oidc_client_id: Option<String>,

    /// OIDC client secret (`AUTH__OIDC_CLIENT_SECRET`); never printed.
    #[arg(long)]
    pub oidc_client_secret: Option<String>,

    /// OIDC redirect URL (`AUTH__OIDC_REDIRECT_URL`).
    #[arg(long)]
    pub oidc_redirect_url: Option<String>,

    /// Sentry DSN of the backend project (`TELEMETRY__SENTRY_DSN`); backend
    /// telemetry stays off when unset.
    #[arg(long)]
    pub sentry_dsn: Option<String>,

    /// Sentry DSN of the browser project (`TELEMETRY__BROWSER_SENTRY_DSN`);
    /// browser telemetry stays off when unset.
    #[arg(long)]
    pub browser_sentry_dsn: Option<String>,

    /// Sentry environment tag (`TELEMETRY__ENVIRONMENT`, default
    /// `production`).
    #[arg(long)]
    pub environment: Option<String>,

    /// Share of transactions sent, 0 to 1
    /// (`TELEMETRY__TRACES_SAMPLE_RATE`, default `1.0`).
    #[arg(long)]
    pub traces_sample_rate: Option<f32>,

    /// Share of browser sessions recorded as a replay, 0 to 1
    /// (`TELEMETRY__REPLAYS_SESSION_SAMPLE_RATE`, default `0.1`).
    #[arg(long)]
    pub replays_session_sample_rate: Option<f32>,

    /// Share of the other browser sessions whose replay is kept on an error,
    /// 0 to 1 (`TELEMETRY__REPLAYS_ON_ERROR_SAMPLE_RATE`, default `1.0`).
    #[arg(long)]
    pub replays_on_error_sample_rate: Option<f32>,

    /// Log filter (`TELEMETRY__LOG_FILTER`, default `info`).
    #[arg(long)]
    pub log_filter: Option<String>,

    /// Public origin for CORS, CSP frame-ancestors and Secure cookies
    /// (`API__PUBLIC_DOMAIN`); unset = localhost dev.
    #[arg(long)]
    pub public_domain: Option<String>,

    /// Extra origins allowed to embed rooms, space-separated
    /// (`API__EMBED_FRAME_ANCESTORS`).
    #[arg(long)]
    pub embed_frame_ancestors: Option<String>,

    /// Trusted proxies as CIDRs, comma-separated (`API__TRUSTED_PROXIES`).
    #[arg(long, value_delimiter = ',')]
    pub trusted_proxies: Vec<String>,
}

/// A list flag as one array layer. An empty list sets nothing, so the lower
/// layers keep their value.
fn list_override(cli: CliOverrides, flag: &str, key: &str, values: &[String]) -> CliOverrides {
    if values.is_empty() {
        return cli;
    }
    let items = values.iter().map(|v| Value::String(v.clone())).collect();
    cli.set(flag.to_owned(), key, Value::Array(items))
}

/// Converts a `u64` flag to the TOML integer the loader stores. TOML
/// integers are `i64`; a value that does not fit becomes `i64::MAX`, which
/// every range in [`ServeArgs::validate`](crate::config::ServeArgs::validate)
/// rejects.
fn as_int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

impl ServeFlags {
    /// The flags as the highest-priority layer. Only flags the user passed
    /// appear; `--config`/`--env-file` select files and are not settings.
    #[must_use]
    pub fn overrides(&self) -> CliOverrides {
        let cli = CliOverrides::new().set_opt("--port", "port", self.port.map(i64::from));
        let cli = self.store_overrides(cli);
        let cli = self.media_overrides(cli);
        let cli = self.realtime_overrides(cli);
        let cli = self.auth_overrides(cli);
        let cli = self.telemetry_overrides(cli);
        self.api_overrides(cli)
    }

    /// `[store]` flags.
    fn store_overrides(&self, cli: CliOverrides) -> CliOverrides {
        cli.set_opt("--valkey-url", "store.valkey_url", self.valkey_url.clone())
            .set_opt(
                "--valkey-op-timeout-ms",
                "store.valkey_op_timeout_ms",
                self.valkey_op_timeout_ms.map(as_int),
            )
            .set_opt(
                "--database-url",
                "store.database_url",
                self.database_url.clone(),
            )
    }

    /// `[media]` flags.
    fn media_overrides(&self, cli: CliOverrides) -> CliOverrides {
        let cli = cli
            .set_opt("--ytdlp-bin", "media.ytdlp_bin", self.ytdlp_bin.clone())
            .set_opt(
                "--ytdlp-max-concurrent",
                "media.ytdlp_max_concurrent",
                self.ytdlp_max_concurrent.map(i64::from),
            )
            .set_opt(
                "--ytdlp-timeout-ms",
                "media.ytdlp_timeout_ms",
                self.ytdlp_timeout_ms.map(as_int),
            )
            .set_opt(
                "--egress-listen",
                "media.egress_listen",
                self.egress_listen.clone(),
            )
            .set_opt("--http-proxy", "media.http_proxy", self.http_proxy.clone())
            .set_opt(
                "--https-proxy",
                "media.https_proxy",
                self.https_proxy.clone(),
            )
            .set_opt("--no-proxy", "media.no_proxy", self.no_proxy.clone());
        // Comma-split and repeated occurrences both arrive as one list here.
        list_override(
            cli,
            "--proxy-allow-private-hosts",
            "media.proxy_allow_private_hosts",
            &self.proxy_allow_private_hosts,
        )
    }

    /// `[realtime]` flags.
    fn realtime_overrides(&self, cli: CliOverrides) -> CliOverrides {
        cli.set_opt(
            "--temp-room-sweep-interval-secs",
            "realtime.temp_room_sweep_interval_secs",
            self.temp_room_sweep_interval_secs.map(as_int),
        )
        .set_opt(
            "--youtube-iframe-default",
            "realtime.youtube_iframe_default",
            self.youtube_iframe_default,
        )
        .set_opt(
            "--room-participants-limit",
            "realtime.room_participants_limit",
            self.room_participants_limit.map(i64::from),
        )
        .set_opt(
            "--room-playlist-limit",
            "realtime.room_playlist_limit",
            self.room_playlist_limit.map(i64::from),
        )
        .set_opt(
            "--room-action-log-limit",
            "realtime.room_action_log_limit",
            self.room_action_log_limit.map(i64::from),
        )
        .set_opt(
            "--playlist-import-max-items",
            "realtime.playlist_import_max_items",
            self.playlist_import_max_items.map(i64::from),
        )
        .set_opt(
            "--resolve-queue-delay-ms",
            "realtime.resolve_queue_delay_ms",
            self.resolve_queue_delay_ms.map(as_int),
        )
    }

    /// `[auth]` flags.
    fn auth_overrides(&self, cli: CliOverrides) -> CliOverrides {
        cli.set_opt(
            "--password-min-length",
            "auth.password_min_length",
            self.password_min_length.map(i64::from),
        )
        .set_opt(
            "--local-auth-enabled",
            "auth.local_auth_enabled",
            self.local_auth_enabled,
        )
        .set_opt(
            "--allow-anonymous",
            "auth.allow_anonymous",
            self.allow_anonymous,
        )
        .set_opt(
            "--oidc-issuer",
            "auth.oidc_issuer",
            self.oidc_issuer.clone(),
        )
        .set_opt(
            "--oidc-client-id",
            "auth.oidc_client_id",
            self.oidc_client_id.clone(),
        )
        .set_opt(
            "--oidc-client-secret",
            "auth.oidc_client_secret",
            self.oidc_client_secret.clone(),
        )
        .set_opt(
            "--oidc-redirect-url",
            "auth.oidc_redirect_url",
            self.oidc_redirect_url.clone(),
        )
    }

    /// `[telemetry]` flags.
    fn telemetry_overrides(&self, cli: CliOverrides) -> CliOverrides {
        cli.set_opt(
            "--sentry-dsn",
            "telemetry.sentry_dsn",
            self.sentry_dsn.clone(),
        )
        .set_opt(
            "--browser-sentry-dsn",
            "telemetry.browser_sentry_dsn",
            self.browser_sentry_dsn.clone(),
        )
        .set_opt(
            "--environment",
            "telemetry.environment",
            self.environment.clone(),
        )
        .set_opt(
            "--traces-sample-rate",
            "telemetry.traces_sample_rate",
            self.traces_sample_rate,
        )
        .set_opt(
            "--replays-session-sample-rate",
            "telemetry.replays_session_sample_rate",
            self.replays_session_sample_rate,
        )
        .set_opt(
            "--replays-on-error-sample-rate",
            "telemetry.replays_on_error_sample_rate",
            self.replays_on_error_sample_rate,
        )
        .set_opt(
            "--log-filter",
            "telemetry.log_filter",
            self.log_filter.clone(),
        )
    }

    /// `[api]` flags.
    fn api_overrides(&self, cli: CliOverrides) -> CliOverrides {
        let cli = cli
            .set_opt(
                "--public-domain",
                "api.public_domain",
                self.public_domain.clone(),
            )
            .set_opt(
                "--embed-frame-ancestors",
                "api.embed_frame_ancestors",
                self.embed_frame_ancestors.clone(),
            );
        list_override(
            cli,
            "--trusted-proxies",
            "api.trusted_proxies",
            &self.trusted_proxies,
        )
    }

    /// The settings these flags alone produce: defaults plus the flags
    /// given, with no environment and no file layer. Used by tests and by
    /// callers that build a config in memory.
    ///
    /// # Errors
    ///
    /// A malformed override key (a programming error, never a user one) or a
    /// type error, in [`rune_config::ConfigErrors`].
    pub fn settings(&self) -> Result<crate::config::ServeArgs, rune_config::ConfigErrors> {
        settings_from_overrides(&self.overrides())
    }
}
