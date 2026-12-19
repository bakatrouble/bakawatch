# Root configuration: `ServeArgs`, loader, flags

Modules: `src/config/mod.rs`, `src/config/loader.rs`, `src/config/flags.rs`.

| Module | Dependencies |
| --- | --- |
| `config/mod.rs` | `serde`, `thiserror`, `bakawatch_api::config::ApiArgs`, `bakawatch_auth::config::AuthArgs`, `bakawatch_media::config::MediaArgs`, `bakawatch_realtime::config::RealtimeArgs`, `bakawatch_store::config::StoreArgs`, `bakawatch_telemetry::config::TelemetryArgs` |
| `config/loader.rs` | `std::path`, `rune_config`, `crate::config::{ServeArgs, ServeFlags}` |
| `config/flags.rs` | `std::path::PathBuf`, `clap::Args`, `rune_config::{CliOverrides, Value}`, `crate::config::loader::settings_from_overrides` |

## `config/mod.rs` — merged settings and rules

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ServeFlags` | re-export of `flags::ServeFlags` | Clap surface. | — |
| `FileLayers` | re-export from `loader` | The two optional file layers. | — |
| `Loaded` | re-export from `loader` | Merged settings + redacted report. | — |
| `default_config_file` | re-export from `loader` | `./config.toml` when it exists. | — |
| `env_mapping` | re-export from `loader` | Environment-name → config-key mapping. | — |
| `load` | re-export from `loader` | Layered load from the process. | — |
| `load_with` | re-export from `loader` | Layered load from explicit inputs. | — |
| `ServeArgs` | `#[derive(Debug, Clone, Deserialize)] #[serde(default)] pub struct` | `port: u16`, `store: StoreArgs`, `media: MediaArgs`, `realtime: RealtimeArgs`, `auth: AuthArgs`, `telemetry: TelemetryArgs`, `api: ApiArgs`. | — |
| `impl Default for ServeArgs` | `fn default() -> Self` | `port = 3000` plus each owning crate's default. | None. |
| `ConfigError` | `#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)] pub enum` | `Missing(&'static str)`, `Invalid { key, value, reason }`, `NoRoomCreators`. `Display` messages name the setting and reason. | — |
| `bounds` | `fn bounds(key: &'static str, value: u64, lo: u64, hi: Option<u64>) -> Result<(), ConfigError>` (private) | Inclusive range check; the reason string is `must be between {lo} and {hi}` or `must be at least {lo}`. | None. |
| `ServeArgs::redacted_valkey_url` | `pub fn redacted_valkey_url(&self) -> String` | `STORE__VALKEY_URL` with `user:pass@` replaced by `***@`; `<missing>` when unset; `***` when the value has no `://`. | None. |
| `ServeArgs::summary` | `pub fn summary(&self) -> String` | One-line startup summary. Never includes the OIDC client secret, the database URL, or URL credentials; proxy URLs are reported as set/unset (`http:{bool}` etc.). Includes port, redacted Valkey URL, public domain, yt-dlp bin/limits, egress listen, caption/iframe flags, the three room limits, import cap, password min, Valkey timeout, sweep interval, private-host allowlist, Jellyfin server count, OIDC/local/anonymous flags, Sentry backend and browser DSN-set flags, environment and log filter. | None. |
| `ServeArgs::validate` | `pub fn validate(&self) -> Result<(), ConfigError>` | Cross-field and range rules (below). | None; pure checks. |

Validation rules in order:

1. `STORE__VALKEY_URL` required and non-blank (`Missing`); must start with
   `redis://` or `rediss://`.
2. `STORE__DATABASE_URL` non-empty; must start with `sqlite:` or `postgres://`.
3. `STORE__VALKEY_OP_TIMEOUT_MS` in `1..=60_000`.
4. `MEDIA__JELLYFIN` parses (`jellyfin_servers()`); a failure becomes `Invalid`
   with the value `<redacted>` (no API key echoed).
5. `MEDIA__YTDLP_MAX_CONCURRENT` ≥ 1.
6. `MEDIA__YTDLP_TIMEOUT_MS` in `1_000..=120_000`.
7. `REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS` in `60..=86_400`.
8. `REALTIME__ROOM_PARTICIPANTS_LIMIT` in `1..=100`.
9. `REALTIME__ROOM_PLAYLIST_LIMIT` in `1..=200`.
10. `REALTIME__ROOM_ACTION_LOG_LIMIT` in `1..=1_000`.
11. `REALTIME__RESOLVE_QUEUE_DELAY_MS` in `0..=60_000`.
12. `AUTH__PASSWORD_MIN_LENGTH` ≥ 8.
13. If OIDC is off, local auth is off and anonymous is off →
    `ConfigError::NoRoomCreators` ("nobody could create rooms").

## `config/loader.rs` — layered loading with `rune-config`

Layers, lowest first: TOML file (only when selected), `.env` file (only when
selected), the environment, the flags. Serde defaults fill the rest.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `SECTIONS` | `const [&str; 6] = ["store","media","realtime","auth","telemetry","api"]` (private) | Sections a setting can live under. | — |
| `SECRET_KEYS` | `const [&str; 6]` (private) | `store.valkey_url`, `store.database_url`, `media.http_proxy`, `media.https_proxy`, `media.no_proxy`, `media.jellyfin` — hidden in the source report. | — |
| `FileLayers` | `#[derive(Debug, Clone, Default)] pub struct` | `config: Option<PathBuf>`, `env_file: Option<PathBuf>`; `None` means "not selected", and then no file is read. | — |
| `FileLayers::selected_by` | `fn selected_by(flags: &ServeFlags) -> Self` (private) | `--config` else `BAKAWATCH_CONFIG`; `--env-file` else `BAKAWATCH_ENV_FILE`. | Reads two environment variables. |
| `Loaded` | `#[derive(Debug, Clone)] pub struct` | `config: ServeArgs`, `report: String` (one `key = value # layer` line per setting, secrets redacted). | — |
| `DEFAULT_CONFIG_FILE` | `pub const &str = "config.toml"` | File read from the working directory when none is selected. | — |
| `default_config_file` | `pub fn default_config_file(dir: &Path) -> Option<PathBuf>` | `dir/config.toml` only when it is a file. | Filesystem stat. |
| `load` | `pub fn load(flags: &ServeFlags) -> Result<Loaded, ConfigErrors>` | File layers from flags/env, then `./config.toml` when it exists, then `load_with(flags, &files, config_env_vars())`. | Reads files and the environment. |
| `load_with` | `pub fn load_with(flags: &ServeFlags, files: &FileLayers, vars: impl IntoIterator<Item=(String,String)>) -> Result<Loaded, ConfigErrors>` | Builds `ConfigLoader`: project file (required when named), dotenv file (required, never expanded), environment with `env_mapping`, CLI overrides, then `.load()` and `finish`. | Reads the named files. |
| `settings_from_overrides` | `pub fn settings_from_overrides(cli: &CliOverrides) -> Result<ServeArgs, ConfigErrors>` | Defaults + overrides, no file and no env layer. | None. |
| `finish` | `fn finish(loaded: &LoadedConfig) -> Result<Loaded, ConfigErrors>` (private) | Deserializes `ServeArgs` and builds the redacted report. | None. |
| `redacted_report` | `pub fn redacted_report(loaded: &LoadedConfig) -> String` | `report_with` hiding `SECRET_KEYS`. | None. |
| `env_mapping` | `pub fn env_mapping() -> EnvMapping` | Empty prefix; explicit kinds for `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` (list), `MEDIA__JELLYFIN_BASE_URL`, `MEDIA__JELLYFIN_API_KEY` (strings, because an API key may look numeric), `AUTH__LOCAL_AUTH_ENABLED`, `AUTH__ALLOW_ANONYMOUS`, `REALTIME__YOUTUBE_CAPTION_ENRICH`, `REALTIME__YOUTUBE_IFRAME_DEFAULT` (booleans, so `1`/`yes`/`on` keep working). | None. |
| `config_env_vars` | `fn config_env_vars() -> Vec<(String, String)>` (private) | Keeps only UTF-8 names/values matching `is_config_var`. | Reads the process environment. |
| `is_config_var` | `fn is_config_var(name: &str) -> bool` (private) | `PORT` (case-insensitive), or `<section>__<key>` with a non-empty key and a known section. | None. |
| `env_path` | `fn env_path(name: &str) -> Option<PathBuf>` (private) | Non-empty path from the environment. | Reads the environment. |

`.env` file values are taken literally (no expansion). Unknown TOML keys are
ignored (no `deny_unknown_fields`).

## `config/flags.rs` — clap surface

Every flag is optional on purpose: a clap default would look like a user-passed
flag and outrank the environment. Defaults live in each crate's `Default`.

| Flag | Config key | Type / notes |
| --- | --- | --- |
| `--config <PATH>` | — (file selector) | TOML layer; also `BAKAWATCH_CONFIG`. |
| `--env-file <PATH>` | — (file selector) | `.env` layer; also `BAKAWATCH_ENV_FILE`. |
| `--port` | `port` | `u16`, default 3000. |
| `--valkey-url` | `store.valkey_url` | required; `redis://`/`rediss://`. |
| `--valkey-op-timeout-ms` | `store.valkey_op_timeout_ms` | default 2000, `1..=60000`. |
| `--database-url` | `store.database_url` | default `sqlite://data/bakawatch.db`. |
| `--ytdlp-bin` | `media.ytdlp_bin` | default `yt-dlp`. |
| `--ytdlp-max-concurrent` | `media.ytdlp_max_concurrent` | default 2. |
| `--ytdlp-timeout-ms` | `media.ytdlp_timeout_ms` | default 30000, `1000..=120000`. |
| `--egress-listen` | `media.egress_listen` | default `127.0.0.1:0`. |
| `--http-proxy` / `--https-proxy` / `--no-proxy` | `media.http_proxy` / `media.https_proxy` / `media.no_proxy` | upstream for the egress proxy. |
| `--proxy-allow-private-hosts` | `media.proxy_allow_private_hosts` | comma-delimited list. |
| `--temp-room-sweep-interval-secs` | `realtime.temp_room_sweep_interval_secs` | default 600, `60..=86400`. |
| `--youtube-iframe-default` | `realtime.youtube_iframe_default` | boolean. |
| `--room-participants-limit` | `realtime.room_participants_limit` | default 100, `1..=100`. |
| `--room-playlist-limit` | `realtime.room_playlist_limit` | default 50, `1..=200`. |
| `--room-action-log-limit` | `realtime.room_action_log_limit` | default 500, `1..=1000`. |
| `--playlist-import-max-items` | `realtime.playlist_import_max_items` | default 50. |
| `--resolve-queue-delay-ms` | `realtime.resolve_queue_delay_ms` | default 5000, `0..=60000`. |
| `--password-min-length` | `auth.password_min_length` | default 12, at least 8. |
| `--local-auth-enabled` | `auth.local_auth_enabled` | boolean, default true. |
| `--allow-anonymous` | `auth.allow_anonymous` | boolean, default true. |
| `--oidc-issuer` / `--oidc-client-id` / `--oidc-client-secret` / `--oidc-redirect-url` | `auth.oidc_*` | secret never printed. |
| `--sentry-dsn` | `telemetry.sentry_dsn` | Backend Sentry project; unset = backend telemetry off. |
| `--browser-sentry-dsn` | `telemetry.browser_sentry_dsn` | Browser Sentry project, served by `GET /api/telemetry`; unset = browser telemetry off. |
| `--environment` | `telemetry.environment` | Sentry `environment` tag, default `production`. |
| `--traces-sample-rate` | `telemetry.traces_sample_rate` | Share of transactions sent, `0..=1`, default `1.0`. |
| `--replays-session-sample-rate` | `telemetry.replays_session_sample_rate` | Share of browser sessions recorded as a session replay, `0..=1`, default `0.1`. |
| `--replays-on-error-sample-rate` | `telemetry.replays_on_error_sample_rate` | Share of the other browser sessions whose replay is kept on an error, `0..=1`, default `1.0`. |
| `--log-filter` | `telemetry.log_filter` | default `info`. |
| `--public-domain` | `api.public_domain` | CORS/CSP/Secure-cookie origin. |
| `--embed-frame-ancestors` | `api.embed_frame_ancestors` | space-separated extra origins. |
| `--trusted-proxies` | `api.trusted_proxies` | comma-separated CIDRs (or bare addresses) whose `X-Forwarded-For` is trusted; default empty. Validated in `ServeArgs::validate`. |

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ServeFlags` | `#[derive(Debug, Clone, Args)] pub struct` | The fields above. | — |
| `as_int` | `fn as_int(value: u64) -> i64` (private) | `i64::try_from`, else `i64::MAX` (every range check then rejects it). | None. |
| `ServeFlags::overrides` | `pub fn overrides(&self) -> CliOverrides` | Only flags the user passed; `--config`/`--env-file` are selectors, not settings. | None. |
| `ServeFlags::store_overrides` | `fn store_overrides(&self, cli) -> CliOverrides` (private) | `[store]` flags. | None. |
| `ServeFlags::media_overrides` | `fn media_overrides(&self, cli) -> CliOverrides` (private) | `[media]` flags; an empty private-host list adds nothing, otherwise a `Value::Array`. | None. |
| `ServeFlags::realtime_overrides` | `fn realtime_overrides(&self, cli) -> CliOverrides` (private) | `[realtime]` flags. | None. |
| `ServeFlags::auth_overrides` | `fn auth_overrides(&self, cli) -> CliOverrides` (private) | `[auth]` flags. | None. |
| `ServeFlags::telemetry_overrides` | `fn telemetry_overrides(&self, cli) -> CliOverrides` (private) | `[telemetry]` flags. | None. |
| `ServeFlags::api_overrides` | `fn api_overrides(&self, cli) -> CliOverrides` (private) | `[api]` flags. | None. |
| `ServeFlags::settings` | `pub fn settings(&self) -> Result<ServeArgs, rune_config::ConfigErrors>` | Defaults + these flags, no env/file layer (tests, in-memory configs). | None beyond a malformed override key. |
