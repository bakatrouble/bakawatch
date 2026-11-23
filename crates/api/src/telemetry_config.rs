//! `ServeConfig` → [`TelemetryConfig`](bakawatch_telemetry::init::TelemetryConfig) seam.
//!
//! The config crate never imports the telemetry crate; this filler reads the
//! resolved endpoint, headers, and service name here and hands it to telemetry.

use bakawatch_config::ServeConfig;
use bakawatch_telemetry::init::TelemetryConfig;

/// Build the telemetry config from the already-parsed serve config: the
/// resolved endpoint, headers, service name, and log directive. The
/// log-directive parse with its `info` fallback lives in the telemetry crate.
#[must_use]
pub fn telemetry_config_from_serve(cfg: &ServeConfig) -> TelemetryConfig {
    TelemetryConfig {
        endpoint: cfg.otlp_endpoint(),
        headers: cfg.otlp_headers(),
        service_name: cfg.otel_service_name.clone(),
        log_directive: cfg.log_directive().to_owned(),
    }
}
