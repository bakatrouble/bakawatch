//! Backend telemetry: Sentry traces, logs and errors plus the `http.server`
//! span middleware.
//!
//! OFF by default: with no DSN, [`init::TelemetryConfig::init`] installs only
//! the stdout subscriber and returns `None` (no client, no network). With a
//! DSN, the Sentry SDK sends the `tracing` spans as transactions, events as
//! structured logs, `ERROR` events as issues, and panics.
//! Verbosity comes from `TELEMETRY__LOG_FILTER` (default `info`). Log and
//! error text passes [`redact::redact`] through [`scrub`]; span fields are
//! redacted where the span is created.
//!
//! Room ids are petname slugs and ship raw; see
//! [`redact`] for the policy.

pub mod config;
pub mod http_span;
pub mod init;
pub mod redact;
pub mod scrub;
pub mod tunnel;
pub mod ws_span;
