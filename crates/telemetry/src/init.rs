//! Sentry client setup and subscriber installation.

use sentry::integrations::tracing::{ErrorLayer, LogLayer, SpanLayer};
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::scrub::{scrub_event, scrub_log};

/// Parse a log directive as a tracing `EnvFilter`, falling back to `info`
/// on syntax errors (fail-open logging, never a startup panic).
#[must_use]
pub fn parse_log_filter(directive: &str) -> tracing_subscriber::EnvFilter {
    let directive = directive.trim();
    let directive = if directive.is_empty() {
        "info"
    } else {
        directive
    };
    directive.parse().unwrap_or_else(|_| "info".into())
}

/// Config for [`TelemetryConfig::init`]. Built by
/// [`TelemetryArgs::telemetry_config`](crate::config::TelemetryArgs::telemetry_config);
/// this crate never reads the environment.
#[derive(Debug, Clone)]
pub struct TelemetryConfig {
    /// Sentry DSN of the backend project, trimmed. `None` (or blank) means OFF.
    pub dsn: Option<String>,
    /// Sentry `environment` tag.
    pub environment: String,
    /// Share of transactions sent, 0 to 1.
    pub traces_sample_rate: f32,
    /// Log filter (`EnvFilter` syntax, default `info`).
    pub log_directive: String,
}

/// The running Sentry client; dropping it flushes the queued events.
pub struct TelemetryGuard {
    _client: sentry::ClientInitGuard,
}

/// Install the base fmt subscriber. Called on every path out of [`TelemetryConfig::init`]
/// so stdout logging never depends on the Sentry config.
fn install_base(log_directive: &str) {
    let _ = tracing_subscriber::registry()
        .with(parse_log_filter(log_directive))
        .with(tracing_subscriber::fmt::layer())
        .try_init();
}

/// Git revision of the running build: `BAKAWATCH_GIT_SHA` from the environment
/// (set by the container image). `None` when it is unset, empty or `unknown`.
#[must_use]
pub fn release() -> Option<String> {
    std::env::var("BAKAWATCH_GIT_SHA")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && value != "unknown")
}

impl TelemetryConfig {
    /// Install fmt logging plus, when a DSN is set, the Sentry client with the
    /// span, log and error layers. `None` (telemetry OFF, or a DSN that does
    /// not parse) touches no network.
    #[must_use]
    pub fn init(&self) -> Option<TelemetryGuard> {
        let dsn = self
            .dsn
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let Some(dsn) = dsn else {
            install_base(&self.log_directive);
            return None;
        };
        if dsn.parse::<sentry::types::Dsn>().is_err() {
            install_base(&self.log_directive);
            tracing::warn!("telemetry disabled: TELEMETRY__SENTRY_DSN is not a DSN");
            return None;
        }
        // The crate graph enables both the ring and aws-lc providers, so no
        // process default exists until one is installed explicitly. The
        // transport builds its rustls client at init. Idempotent:
        // already-installed is an `Err`.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        // `dsn` parsed above, so the builder's own parse cannot fail.
        let options = sentry::ClientOptions::new()
            .dsn(dsn)
            .maybe_release(release())
            .environment(self.environment.trim().to_owned())
            .traces_sample_rate(self.traces_sample_rate.clamp(0.0, 1.0))
            .before_send(scrub_event)
            .before_send_log(scrub_log);
        let client = sentry::init(options);
        // Combined subscriber keeps the log format identical on or off.
        let _ = tracing_subscriber::registry()
            .with(parse_log_filter(&self.log_directive))
            .with(tracing_subscriber::fmt::layer())
            .with(SpanLayer::new())
            .with(LogLayer::new())
            .with(ErrorLayer::new().with_filter(LevelFilter::ERROR))
            .try_init();
        Some(TelemetryGuard { _client: client })
    }
}
