//! Backend telemetry: OTLP traces + logs plus the `http.server` span middleware.
//!
//! OFF by default: with `OTEL_EXPORTER_OTLP_ENDPOINT` unset or blank,
//! [`init`] installs nothing OpenTelemetry-related and returns `None` (no
//! exporter, panic, or network). When set, a span layer plus an
//! event-to-OTel-logs bridge export OTLP/HTTP protobuf to `{base}/v1/*`.
//! Verbosity comes from `BAKASYNC_LOG` (default `info`); values pass
//! [`bakasync_domain::redact::redact`].
//!
//! Room ids are petname slugs and ship raw; see
//! [`bakasync_domain::redact`] for the policy.

pub mod http_span;
pub mod init;
pub mod log_bridge;
pub mod ws_span;

pub use http_span::http_span_middleware;
pub use init::{TelemetryConfig, TelemetryGuard, init, otlp_signal_url, parse_log_filter};
pub use ws_span::ws_message_span;
