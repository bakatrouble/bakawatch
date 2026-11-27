//! Backend telemetry: OTLP traces + logs plus the `http.server` span middleware.
//!
//! OFF by default: with `OTEL_EXPORTER_OTLP_ENDPOINT` unset or blank,
//! `TelemetryConfig::init` installs nothing OpenTelemetry-related and returns `None` (no
//! exporter, panic, or network). When set, a span layer plus an
//! event-to-OTel-logs bridge export OTLP/HTTP protobuf to `{base}/v1/*`.
//! Verbosity comes from `BAKAWATCH_LOG` (default `info`); values pass
//! [`redact::redact`].
//!
//! Room ids are petname slugs and ship raw; see
//! [`redact`] for the policy.

pub mod config;
pub mod http_span;
pub mod init;
pub mod log_bridge;
pub mod otlp_headers;
pub mod redact;
pub mod ws_span;
