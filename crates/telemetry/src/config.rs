//! Telemetry-owned settings ([`TelemetryArgs`]).
//!
//! Precedence, highest first: command-line flag, environment variable,
//! `.env` file, TOML file, the defaults in [`TelemetryArgs::default`]. The
//! root crate merges the layers (`src/config/loader.rs`) and flattens this
//! struct into `ServeArgs`; it hands [`TelemetryArgs::telemetry_config`] to
//! [`init`](crate::init::init).
//!
//! Environment names are the `[telemetry]` TOML keys in upper case under the
//! `TELEMETRY__` prefix: `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT`,
//! `TELEMETRY__OTEL_SERVICE_NAME`, `TELEMETRY__LOG_FILTER`. In a TOML file
//! they are `[telemetry] otel_exporter_otlp_endpoint`, and so on.

use serde::Deserialize;

use crate::init::TelemetryConfig;

/// OTLP exporter, service name, and log filter.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct TelemetryArgs {
    /// OTLP/HTTP collector base URL. Telemetry is OFF when unset
    /// or empty: no exporter, no panic, no network. Example:
    /// `http://alloy:4318`.
    pub otel_exporter_otlp_endpoint: Option<String>,

    /// `service.name` resource attribute for exported telemetry
    /// (default `bakawatch`).
    pub otel_service_name: String,

    /// Log filter (tracing `EnvFilter` syntax, default `info`). Applied to
    /// both stdout and the OTel log/span layers. Verbose backend tracing:
    /// `info,bakawatch=debug` (decision points), `info,bakawatch=trace`
    /// (also per-frame relay ticks, off by default).
    pub log_filter: String,
}

impl Default for TelemetryArgs {
    fn default() -> Self {
        Self {
            otel_exporter_otlp_endpoint: None,
            otel_service_name: "bakawatch".to_owned(),
            log_filter: "info".to_owned(),
        }
    }
}

impl TelemetryArgs {
    /// OTLP collector base URL, trimmed. `None` when unset or blank:
    /// telemetry stays OFF (no exporter, no network).
    #[must_use]
    pub fn otlp_endpoint(&self) -> Option<String> {
        self.otel_exporter_otlp_endpoint
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    }

    /// Log filter as configured (`TELEMETRY__LOG_FILTER`, default `info`).
    #[must_use]
    pub fn log_directive(&self) -> &str {
        let directive = self.log_filter.trim();
        if directive.is_empty() {
            "info"
        } else {
            directive
        }
    }

    /// Build the telemetry config: the resolved endpoint, service name, and
    /// log directive. The log-directive parse with its `info` fallback lives
    /// in [`crate::init::parse_log_filter`].
    #[must_use]
    pub fn telemetry_config(&self) -> TelemetryConfig {
        TelemetryConfig {
            endpoint: self.otlp_endpoint(),
            service_name: self.otel_service_name.clone(),
            log_directive: self.log_directive().to_owned(),
        }
    }
}
