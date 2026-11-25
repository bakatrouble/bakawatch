# Telemetry config, initialization, build revision

Modules: `crates/telemetry/src/config.rs`, `init.rs`, `build.rs`.

| Module | Dependencies |
| --- | --- |
| `config.rs` | `serde`, `crate::init::TelemetryConfig` |
| `init.rs` | `opentelemetry` (global tracer/propagator), `opentelemetry_otlp` (span/log exporters), `opentelemetry_sdk` (`Resource`, `SdkTracerProvider`, `SdkLoggerProvider`, `TraceContextPropagator`), `tracing_subscriber`, `tracing_opentelemetry`, `crate::log_bridge` |
| `build.rs` | `std::process::Command` |

## `config.rs` — `TelemetryArgs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `TelemetryArgs` | `#[derive(Debug, Clone, Deserialize)] #[serde(default)] pub struct` | `otel_exporter_otlp_endpoint: Option<String>` (collector base URL; OFF when unset/blank), `otel_service_name: String` (default `bakawatch`), `log_filter: String` (default `info`). | — |
| `impl Default` | `fn default() -> Self` | `None`, `"bakawatch"`, `"info"`. | None. |
| `TelemetryArgs::otlp_endpoint` | `pub fn otlp_endpoint(&self) -> Option<String>` | Trimmed endpoint; `None` when unset or blank (telemetry stays OFF). | None. |
| `TelemetryArgs::log_directive` | `pub fn log_directive(&self) -> &str` | Trimmed filter, `info` when blank. | None. |
| `TelemetryArgs::telemetry_config` | `pub fn telemetry_config(&self) -> TelemetryConfig` | Bundles the resolved endpoint, service name and log directive for `init`. | None. |

Environment names: `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT`,
`TELEMETRY__OTEL_SERVICE_NAME`, `TELEMETRY__LOG_FILTER`; TOML keys under
`[telemetry]`.

## `init.rs` — exporter setup and subscriber installation

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `otlp_signal_url` | `pub fn otlp_signal_url(base: &str, path: &str) -> String` | `{base trimmed of trailing /}{path}`; a programmatic exporter endpoint is used verbatim, so the signal path must be appended here. | None. |
| `parse_log_filter` | `pub fn parse_log_filter(directive: &str) -> tracing_subscriber::EnvFilter` | Parses the directive; blank or syntax error → `info` (fail-open logging, never a startup panic). | None. |
| `TelemetryConfig` | `#[derive(Debug, Clone)] pub struct` | `endpoint: Option<String>`, `service_name: String`, `log_directive: String`. | — |
| `TelemetryGuard` | `pub struct` | Holds `SdkTracerProvider` and `SdkLoggerProvider`. | — |
| `impl Drop for TelemetryGuard` | `fn drop(&mut self)` | `shutdown()` on both providers (flushes the batch pipelines); errors ignored. | Flushes and stops exporters. |
| `install_base` | `fn install_base(log_directive: &str)` (private) | `registry().with(filter).with(fmt::layer()).try_init()`; a second install is ignored. | Installs the global subscriber. |
| `init` | `pub fn init(cfg: &TelemetryConfig) -> Option<TelemetryGuard>` | Trims the endpoint; OFF → `install_base` + `None`. Otherwise: build the `Resource` (`service.name`, `service.version`, `vcs.ref.head.revision`), build the HTTP span exporter (`/v1/traces`); on failure install base logging and return `None`; build the batch tracer provider and set it globally; create the tracer `bakawatch` and the `tracing_opentelemetry` layer; build the HTTP log exporter (`/v1/logs`); on failure install base logging and return `None`; build the batch logger provider and the `OtelLogBridge`; install the `TraceContextPropagator`; install the combined subscriber (filter + fmt + otel layer + bridge); return the guard. | Installs the global subscriber and tracer provider, sets the global propagator, creates batch exporters. Startup never panics on config input. |

Signal paths: `{endpoint}/v1/traces` and `{endpoint}/v1/logs`.

## `build.rs` — git revision

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `main` | `fn main()` | Emits `cargo:rustc-env=BAKAWATCH_GIT_SHA=...`; `GIT_SHA` env wins when set and non-empty (the Docker build passes it because `.git` is not in the build context), else `git rev-parse --short=12 HEAD`, else `unknown`. Rerun triggers on `GIT_SHA` and `../../.git/HEAD`, `../../.git/refs`. | Runs `git` at build time. |
| `git_head` | `fn git_head() -> Option<String>` (private) | Runs `git rev-parse --short=12 HEAD`; `None` on a failed command, non-zero exit, non-UTF-8 or empty output. | Spawns a process. |
