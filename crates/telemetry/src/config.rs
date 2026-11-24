//! Telemetry-owned settings, as one clap group (`TelemetryArgs`).
//!
//! Precedence is flag > env > default. The root crate flattens this group
//! into `ServeArgs` and hands [`TelemetryArgs::telemetry_config`] to
//! [`init`](crate::init::init).

use clap::Args;

use crate::init::TelemetryConfig;

/// OTLP exporter, service name, and log filter.
#[derive(Debug, Clone, Args)]
pub struct TelemetryArgs {
    /// OTLP/HTTP collector base URL. Telemetry is OFF when unset
    /// or empty: no exporter, no panic, no network. Example:
    /// `http://alloy:4318`.
    #[arg(long, env = "OTEL_EXPORTER_OTLP_ENDPOINT")]
    pub otel_exporter_otlp_endpoint: Option<String>,

    /// `service.name` resource attribute for exported telemetry.
    #[arg(long, env = "OTEL_SERVICE_NAME", default_value = "bakawatch")]
    pub otel_service_name: String,

    /// Log filter (tracing `EnvFilter` syntax, default `info`). Applied to
    /// both stdout and the OTel log/span layers. Verbose backend tracing:
    /// `info,bakawatch=debug` (decision points), `info,bakawatch=trace`
    /// (also per-frame relay ticks, off by default).
    #[arg(long, env = "BAKAWATCH_LOG", default_value = "info")]
    pub log_filter: String,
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

    /// Log filter as configured (`BAKAWATCH_LOG`, default `info`).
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
