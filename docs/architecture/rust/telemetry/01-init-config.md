# Telemetry config and initialization

Modules: `crates/telemetry/src/config.rs`, `init.rs`.

| Module | Dependencies |
| --- | --- |
| `config.rs` | `serde`, `crate::init::TelemetryConfig` |
| `init.rs` | `sentry` (`ClientOptions`, `ClientInitGuard`, `types::Dsn`, tracing `SpanLayer`/`LogLayer`/`ErrorLayer`), `rustls` (aws-lc-rs provider), `tracing_subscriber`, `crate::scrub` |

## `config.rs` — `TelemetryArgs`

Precedence, highest first: command-line flag, environment variable, `.env` file,
TOML file, `TelemetryArgs::default`. The root crate holds it as the `telemetry` field of
`ServeArgs` (`[telemetry]` table, `src/config/mod.rs`).

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `TelemetryArgs` | `#[derive(Debug, Clone, Deserialize)] #[serde(default)] pub struct` | `sentry_dsn: Option<String>` (backend project), `browser_sentry_dsn: Option<String>` (browser project), `environment: String` (default `production`), `traces_sample_rate: f32` (default `1.0`), `replays_session_sample_rate: f32` (default `0.1`), `replays_on_error_sample_rate: f32` (default `1.0`), `log_filter: String` (default `info`). The two replay rates are read by the browser only (served by `GET /api/telemetry`); the backend Sentry client does not record replays. | — |
| `impl Default` | `fn default() -> Self` | The defaults above; both DSNs `None`. | None. |
| `TelemetryArgs::backend_dsn` | `pub fn backend_dsn(&self) -> Option<String>` | Trimmed `sentry_dsn`; `None` when unset or blank. | None. |
| `TelemetryArgs::browser_dsn` | `pub fn browser_dsn(&self) -> Option<String>` | Trimmed `browser_sentry_dsn`; `None` when unset or blank. Served by `GET /api/telemetry`. | None. |
| `TelemetryArgs::browser_tunnel` | `pub fn browser_tunnel(&self) -> Option<TunnelTarget>` | `browser_dsn()` as a `TunnelTarget` (`tunnel.rs`); `None` when unset or not a DSN. See [04-tunnel.md](04-tunnel.md). | None. |
| `TelemetryArgs::environment_name` | `pub fn environment_name(&self) -> String` | Trimmed `environment`; `production` when blank. | None. |
| `TelemetryArgs::log_directive` | `pub fn log_directive(&self) -> &str` | Trimmed `log_filter`; `info` when blank. | None. |
| `TelemetryArgs::telemetry_config` | `pub fn telemetry_config(&self) -> TelemetryConfig` | Bundles the backend DSN, environment, traces sample rate and log directive for `init`. The replay rates are not part of `TelemetryConfig`. | None. |

Environment names: `TELEMETRY__SENTRY_DSN`, `TELEMETRY__BROWSER_SENTRY_DSN`,
`TELEMETRY__ENVIRONMENT`, `TELEMETRY__TRACES_SAMPLE_RATE`,
`TELEMETRY__REPLAYS_SESSION_SAMPLE_RATE`, `TELEMETRY__REPLAYS_ON_ERROR_SAMPLE_RATE`,
`TELEMETRY__LOG_FILTER`. CLI flags: `--sentry-dsn`, `--browser-sentry-dsn`,
`--environment`, `--traces-sample-rate`, `--replays-session-sample-rate`,
`--replays-on-error-sample-rate`, `--log-filter` (`src/config/flags.rs`).
In a TOML file they are the `[telemetry]` keys `sentry_dsn`, and so on.

## `init.rs` — Sentry client and subscriber

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `parse_log_filter` | `pub fn parse_log_filter(directive: &str) -> tracing_subscriber::EnvFilter` | Parses the directive; blank or syntax error → `info` (fail-open logging, never a startup panic). | None. |
| `TelemetryConfig` | `#[derive(Debug, Clone)] pub struct` | `dsn: Option<String>`, `environment: String`, `traces_sample_rate: f32`, `log_directive: String`. | — |
| `TelemetryGuard` | `pub struct { _client: sentry::ClientInitGuard }` | Keeps the Sentry client alive. | Dropping it closes the client. |
| `install_base` | `fn install_base(log_directive: &str)` (private) | `registry().with(filter).with(fmt::layer()).try_init()`; a second install is ignored. | Installs the global subscriber. |
| `release` | `pub fn release() -> Option<String>` | `BAKAWATCH_GIT_SHA` from the environment, trimmed; `None` when unset, empty or `unknown`. | Reads the process environment. |
| `TelemetryConfig::init` | `pub fn init(&self) -> Option<TelemetryGuard>` | No DSN, or a blank one → `install_base` + `None`. A DSN that does not parse → `install_base`, a `warn!` (`telemetry disabled: TELEMETRY__SENTRY_DSN is not a DSN`) and `None`. Otherwise: install the rustls aws-lc-rs default provider (idempotent, the error on a second install is ignored), build `ClientOptions` (DSN, `release()`, environment, traces sample rate clamped to `0..=1`, `before_send` = `scrub_event`, `before_send_log` = `scrub_log`), call `sentry::init`, install the combined subscriber (filter + fmt + `SpanLayer` + `LogLayer` + `ErrorLayer` filtered to `ERROR`), return the guard. | Creates the Sentry client and its background transport; installs the global subscriber and the process TLS provider. Startup never panics on config input. |

The Sentry client is built only after the DSN parses, so the SDK's own parse
cannot fail.

Called from `src/main.rs`: `let _telemetry = config.telemetry.telemetry_config().init();`
after config load, and the guard is dropped last in `main`.
