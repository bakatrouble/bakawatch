//! Serve settings: the merged, typed [`ServeArgs`] the binary runs on, the
//! cross-field rules, and the startup summary.
//!
//! # Layers
//!
//! [`ServeArgs`] is filled by [`load`] (`loader.rs`) from `rune-config`
//! layers, highest precedence first:
//!
//! 1. command-line flags ([`ServeFlags`], passed in as overrides),
//! 2. environment variables,
//! 3. the `.env` file, only with `--env-file <path>` or
//!    `BAKAWATCH_ENV_FILE`,
//! 4. the TOML file: `--config <path>`, `BAKAWATCH_CONFIG`, or `./config.toml`
//!    in the working directory when that file exists,
//! 5. the defaults in each owning crate's `Default` impl (through serde).
//!
//! Only `./config.toml` is picked up on its own, and only when it exists; the
//! `.env` file is never read unless named. Unknown TOML keys are ignored (no
//! `deny_unknown_fields`); a bad value is reported with its layer and key.
//!
//! # Names
//!
//! A setting lives in its owning crate's section: `store`, `media`,
//! `realtime`, `auth`, `telemetry`, `api`. The TOML key is `[store]
//! valkey_url`; the environment name is the same key in upper case under the
//! section prefix and split by `__`, so `STORE__VALKEY_URL`. `PORT` is the
//! only top-level key. Flags keep the kebab-case flag name
//! (`--valkey-url`). `docs/configuration.md` carries the old-to-new table
//! for the rename.
//!
//! Each owning crate keeps its settings struct (serde, with defaults); clap
//! only defines flags, in [`flags`].
//!
//! Empty values are passed through as-is: an empty numeric or boolean value
//! fails to load (the error names the layer and the key), an empty optional
//! string becomes `Some("")`, an empty `STORE__VALKEY_URL` is reported as
//! missing by [`ServeArgs::validate`], and empty `AUTH__OIDC_*` values count
//! as unset in [`AuthArgs::oidc_enabled`].
//!
//! `MEDIA__EGRESS_LISTEN` and `MEDIA__HTTP_PROXY`/`MEDIA__HTTPS_PROXY`/
//! `MEDIA__NO_PROXY` are the only proxy settings read into config. The
//! proxies are the upstream the in-process egress forwards to; ambient
//! `HTTP_PROXY` and the lowercase spellings are not read (the media HTTP
//! clients call `no_proxy()` and install the egress explicitly).

mod flags;
mod loader;

pub use flags::ServeFlags;
pub use loader::{FileLayers, Loaded, default_config_file, env_mapping, load, load_with};

use bakawatch_api::config::ApiArgs;
use bakawatch_auth::config::AuthArgs;
use bakawatch_media::config::MediaArgs;
use bakawatch_realtime::config::RealtimeArgs;
use bakawatch_store::config::StoreArgs;
use bakawatch_telemetry::config::TelemetryArgs;
use serde::Deserialize;

/// Settings for `serve` (and the top-level flags when no subcommand is given).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ServeArgs {
    /// HTTP port to listen on (default 3000).
    pub port: u16,

    /// Valkey and the SQL metadata database.
    pub store: StoreArgs,

    /// yt-dlp, the egress proxy, and the SSRF allowlist.
    pub media: MediaArgs,

    /// Temporary-room sweep and room limits.
    pub realtime: RealtimeArgs,

    /// Local auth, anonymous access, and OIDC.
    pub auth: AuthArgs,

    /// Sentry DSNs, environment, sampling and log filter.
    pub telemetry: TelemetryArgs,

    /// Public domain and embed settings.
    pub api: ApiArgs,
}

impl Default for ServeArgs {
    fn default() -> Self {
        Self {
            port: 3000,
            store: StoreArgs::default(),
            media: MediaArgs::default(),
            realtime: RealtimeArgs::default(),
            auth: AuthArgs::default(),
            telemetry: TelemetryArgs::default(),
            api: ApiArgs::default(),
        }
    }
}

/// Typed startup configuration error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A required setting is absent from every layer (an empty or
    /// whitespace-only `STORE__VALKEY_URL` is not a URL, so it reports
    /// `Missing`).
    #[error("missing required setting: {0} (environment variable or TOML key)")]
    Missing(&'static str),
    /// A setting is present but cannot be used.
    #[error("invalid value for {key}: {value:?} ({reason})")]
    Invalid {
        /// The environment-style name of the setting.
        key: &'static str,
        /// The offending value.
        value: String,
        /// What is wrong with it.
        reason: String,
    },
    /// Refusal rule: OIDC off, local auth off, anonymous off
    /// means nobody could ever create rooms.
    #[error(
        "refusing to start: OIDC is not configured and AUTH__LOCAL_AUTH_ENABLED=false \
         and AUTH__ALLOW_ANONYMOUS=false, so nobody could create rooms"
    )]
    NoRoomCreators,
}

/// Rejects `value` outside `lo..=hi` (`hi` `None` = no upper bound).
fn bounds(key: &'static str, value: u64, lo: u64, hi: Option<u64>) -> Result<(), ConfigError> {
    if value >= lo && hi.is_none_or(|hi| value <= hi) {
        return Ok(());
    }
    let reason = match hi {
        Some(hi) => format!("must be between {lo} and {hi}"),
        None => format!("must be at least {lo}"),
    };
    Err(ConfigError::Invalid {
        key,
        value: value.to_string(),
        reason,
    })
}

impl ServeArgs {
    /// `STORE__VALKEY_URL` with any `user:pass@` credentials redacted.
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
    /// `AUTH__OIDC_CLIENT_SECRET`, `STORE__DATABASE_URL`, or URL credentials
    /// (Valkey/proxy URLs may carry `user:pass@`; proxy values are reported
    /// as set/unset only).
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "port={} valkey={} public_domain={:?} trusted_proxies={:?} ytdlp_bin={:?} ytdlp_max_concurrent={} \
             ytdlp_timeout_ms={} egress_listen={} youtube_iframe_default={} \
             room_limits=({}/{}/{}) playlist_import_max_items={} password_min_length={} valkey_op_timeout_ms={} temp_room_sweep_interval_secs={} \
             proxy_allow_private_hosts={:?} jellyfin_servers={} proxy={{http:{},https:{},no_proxy:{}}} \
             oidc_enabled={} local_auth_enabled={} allow_anonymous={} sentry={{backend_dsn_set:{},browser_dsn_set:{},environment:{:?}}} log_filter={:?}",
            self.port,
            self.redacted_valkey_url(),
            self.api.public_domain,
            self.api.trusted_proxies,
            self.media.ytdlp_bin,
            self.media.ytdlp_max_concurrent,
            self.media.ytdlp_timeout_ms,
            self.media.egress_listen,
            self.realtime.youtube_iframe_default,
            self.realtime.room_participants_limit,
            self.realtime.room_playlist_limit,
            self.realtime.room_action_log_limit,
            self.realtime.playlist_import_max_items,
            self.auth.password_min_length,
            self.store.valkey_op_timeout_ms,
            self.realtime.temp_room_sweep_interval_secs,
            self.media.proxy_allow_private_hosts_normalized(),
            self.media
                .jellyfin_servers()
                .map_or(0, |servers| servers.len()),
            self.media.http_proxy.is_some(),
            self.media.https_proxy.is_some(),
            self.media.no_proxy.is_some(),
            self.auth.oidc_enabled(),
            self.auth.local_auth_enabled,
            self.auth.allow_anonymous,
            self.telemetry.backend_dsn().is_some(),
            self.telemetry.browser_dsn().is_some(),
            self.telemetry.environment_name(),
            self.telemetry.log_directive(),
        )
    }

    /// Every trusted-proxy entry must be a CIDR or an IP address.
    fn validate_trusted_proxies(&self) -> Result<(), ConfigError> {
        self.api
            .client_ip()
            .map(drop)
            .map_err(|reason| ConfigError::Invalid {
                key: "API__TRUSTED_PROXIES",
                value: self.api.trusted_proxies.join(","),
                reason,
            })
    }

    /// Cross-field rules and the numeric ranges every layer shares. Flags are
    /// type-checked by clap; ranges are checked here so a value from the
    /// environment or a file gets the same rule and the same message.
    pub fn validate(&self) -> Result<(), ConfigError> {
        // Required, but enforced here (not by the loader) so `admin create`
        // and `--help` work without any serve settings. An empty value is not
        // a URL, so it reports the same `Missing` as an absent one.
        let valkey_url = self
            .store
            .valkey_url
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or(ConfigError::Missing("STORE__VALKEY_URL"))?;
        if !valkey_url.starts_with("redis://") && !valkey_url.starts_with("rediss://") {
            return Err(ConfigError::Invalid {
                key: "STORE__VALKEY_URL",
                value: valkey_url.to_owned(),
                reason: "must start with redis:// or rediss://".to_owned(),
            });
        }
        // SQLite by default; Postgres for postgres URLs.
        let database_url = self.store.database_url.trim();
        if database_url.is_empty() {
            return Err(ConfigError::Invalid {
                key: "STORE__DATABASE_URL",
                value: String::new(),
                reason: "must not be empty".to_owned(),
            });
        }
        if !database_url.starts_with("sqlite:") && !database_url.starts_with("postgres://") {
            return Err(ConfigError::Invalid {
                key: "STORE__DATABASE_URL",
                value: database_url.to_owned(),
                reason: "only sqlite: and postgres:// URLs are supported".to_owned(),
            });
        }
        bounds(
            "STORE__VALKEY_OP_TIMEOUT_MS",
            self.store.valkey_op_timeout_ms,
            1,
            Some(60_000),
        )?;
        // Malformed Jellyfin servers stop startup; the message never echoes a
        // key (see `JellyfinConfigError`).
        self.media
            .jellyfin_servers()
            .map_err(|e| ConfigError::Invalid {
                key: "MEDIA__JELLYFIN",
                value: "<redacted>".to_owned(),
                reason: e.to_string(),
            })?;
        bounds(
            "MEDIA__YTDLP_MAX_CONCURRENT",
            u64::from(self.media.ytdlp_max_concurrent),
            1,
            None,
        )?;
        bounds(
            "MEDIA__YTDLP_TIMEOUT_MS",
            self.media.ytdlp_timeout_ms,
            1_000,
            Some(120_000),
        )?;
        bounds(
            "REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS",
            self.realtime.temp_room_sweep_interval_secs,
            60,
            Some(86_400),
        )?;
        bounds(
            "REALTIME__ROOM_PARTICIPANTS_LIMIT",
            u64::from(self.realtime.room_participants_limit),
            1,
            Some(100),
        )?;
        bounds(
            "REALTIME__ROOM_PLAYLIST_LIMIT",
            u64::from(self.realtime.room_playlist_limit),
            1,
            Some(200),
        )?;
        bounds(
            "REALTIME__ROOM_ACTION_LOG_LIMIT",
            u64::from(self.realtime.room_action_log_limit),
            1,
            Some(1_000),
        )?;
        bounds(
            "REALTIME__RESOLVE_QUEUE_DELAY_MS",
            self.realtime.resolve_queue_delay_ms,
            0,
            Some(60_000),
        )?;
        bounds(
            "AUTH__PASSWORD_MIN_LENGTH",
            u64::from(self.auth.password_min_length),
            8,
            None,
        )?;
        self.validate_trusted_proxies()?;
        if !self.auth.oidc_enabled() && !self.auth.local_auth_enabled && !self.auth.allow_anonymous
        {
            return Err(ConfigError::NoRoomCreators);
        }
        Ok(())
    }
}
