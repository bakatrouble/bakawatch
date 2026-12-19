//! Telemetry-owned settings ([`TelemetryArgs`]).
//!
//! Precedence, highest first: command-line flag, environment variable,
//! `.env` file, TOML file, the defaults in [`TelemetryArgs::default`]. The
//! root crate merges the layers (`src/config/loader.rs`) and flattens this
//! struct into `ServeArgs`; it hands [`TelemetryArgs::telemetry_config`] to
//! [`TelemetryConfig::init`].
//!
//! Environment names are the `[telemetry]` TOML keys in upper case under the
//! `TELEMETRY__` prefix: `TELEMETRY__SENTRY_DSN`,
//! `TELEMETRY__BROWSER_SENTRY_DSN`, `TELEMETRY__ENVIRONMENT`,
//! `TELEMETRY__TRACES_SAMPLE_RATE`, `TELEMETRY__REPLAYS_SESSION_SAMPLE_RATE`,
//! `TELEMETRY__REPLAYS_ON_ERROR_SAMPLE_RATE`, `TELEMETRY__LOG_FILTER`. In a TOML file
//! they are `[telemetry] sentry_dsn`, and so on.

use serde::Deserialize;

use crate::init::TelemetryConfig;
use crate::tunnel::TunnelTarget;

/// Sentry projects, environment, sampling and log filter.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct TelemetryArgs {
    /// DSN of the Sentry project the backend reports to. Backend telemetry
    /// is OFF when unset or empty: no client, no network.
    pub sentry_dsn: Option<String>,

    /// DSN of the Sentry project the browser reports to. Browser telemetry
    /// is OFF when unset or empty. The DSN is public: the page receives it
    /// from `GET /api/telemetry`.
    pub browser_sentry_dsn: Option<String>,

    /// Sentry `environment` tag, for the backend and the browser (default
    /// `production`).
    pub environment: String,

    /// Share of transactions sent, 0 to 1 (default `1.0`).
    pub traces_sample_rate: f32,

    /// Share of browser sessions recorded as a session replay, 0 to 1
    /// (default `0.1`). Text and media are recorded unmasked; form inputs
    /// stay masked.
    pub replays_session_sample_rate: f32,

    /// Share of the other browser sessions whose replay is kept when an error
    /// happens, 0 to 1 (default `1.0`).
    pub replays_on_error_sample_rate: f32,

    /// Log filter (tracing `EnvFilter` syntax, default `info`). Applied to
    /// both stdout and the Sentry layers. Verbose backend tracing:
    /// `info,bakawatch=debug` (decision points), `info,bakawatch=trace`
    /// (also per-frame relay ticks, off by default).
    pub log_filter: String,
}

impl Default for TelemetryArgs {
    fn default() -> Self {
        Self {
            sentry_dsn: None,
            browser_sentry_dsn: None,
            environment: "production".to_owned(),
            traces_sample_rate: 1.0,
            replays_session_sample_rate: 0.1,
            replays_on_error_sample_rate: 1.0,
            log_filter: "info".to_owned(),
        }
    }
}

fn non_blank(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

impl TelemetryArgs {
    /// Backend DSN, trimmed. `None` when unset or blank.
    #[must_use]
    pub fn backend_dsn(&self) -> Option<String> {
        non_blank(self.sentry_dsn.as_deref())
    }

    /// Browser DSN, trimmed. `None` when unset or blank.
    #[must_use]
    pub fn browser_dsn(&self) -> Option<String> {
        non_blank(self.browser_sentry_dsn.as_deref())
    }

    /// The browser tunnel's target; `None` without a valid browser DSN.
    #[must_use]
    pub fn browser_tunnel(&self) -> Option<TunnelTarget> {
        self.browser_dsn().and_then(|dsn| TunnelTarget::new(&dsn))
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

    /// Environment tag, `production` when blank.
    #[must_use]
    pub fn environment_name(&self) -> String {
        non_blank(Some(&self.environment)).unwrap_or_else(|| "production".to_owned())
    }

    /// Build the telemetry config: the backend DSN, environment, sampling
    /// and log directive. The log-directive parse with its `info` fallback
    /// lives in [`crate::init::parse_log_filter`].
    #[must_use]
    pub fn telemetry_config(&self) -> TelemetryConfig {
        TelemetryConfig {
            dsn: self.backend_dsn(),
            environment: self.environment_name(),
            traces_sample_rate: self.traces_sample_rate,
            log_directive: self.log_directive().to_owned(),
        }
    }
}
