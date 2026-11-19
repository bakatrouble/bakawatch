//! Backend telemetry (SYNC-100): OTLP traces + logs to self-hosted Grafana.
//!
//! OFF by default: with `OTEL_EXPORTER_OTLP_ENDPOINT` unset or blank,
//! [`init`] installs nothing OpenTelemetry-related and returns `None` (no
//! exporter, panic, or network). When set, a span layer plus an
//! event-to-OTel-logs bridge export OTLP/HTTP protobuf to `{base}/v1/*`.
//! Verbosity comes from `BAKASYNC_LOG` (default `info`); values pass [`redact`].

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use opentelemetry::KeyValue;
use opentelemetry::logs::{LogRecord as _, Logger as _, LoggerProvider as _, Severity};
use opentelemetry_otlp::{LogExporter, SpanExporter, WithExportConfig as _, WithHttpConfig as _};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::{SdkLogger, SdkLoggerProvider};
use opentelemetry_sdk::trace::SdkTracerProvider;
use sha2::{Digest, Sha256};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::config::{ServeConfig, serve::otlp_signal_url};

/// Same-origin browser proxy paths (see `routes::otlp`).
pub const OTLP_TRACES_PATH: &str = "/api/otlp/v1/traces";
/// Same-origin browser proxy paths (see `routes::otlp`).
pub const OTLP_LOGS_PATH: &str = "/api/otlp/v1/logs";
/// Browser OTLP POST bodies above this are rejected with 413.
pub const OTLP_BODY_LIMIT_BYTES: usize = 256 * 1024;

/// Redact one telemetry value: `[REDACTED]`, `[REDACTED_EMAIL]`, a
/// `user:` / `room:` hash pseudonym, or a host-only URL. Key matching is
/// case-insensitive; value-shape checks apply regardless of key.
#[must_use]
pub fn redact(key: &str, value: &str) -> String {
    let k = key.to_lowercase();
    // Secret-bearing keys: credentials, tokens, sessions, capabilities.
    if [
        "usersecret",
        "joinpassword",
        "password",
        "passwd",
        "token",
        "secret",
    ]
    .iter()
    .chain(["session", "cookie", "authorization", "capabilit"].iter())
    .any(|s| k.contains(s))
    {
        return "[REDACTED]".to_owned();
    }
    // Media proxy token path segments: keep the shape, drop the token.
    if value.contains("/api/media/proxy/") {
        return redact_proxy_path(value);
    }
    // User ids and usernames hash to a stable pseudonym.
    if k.contains("user") || k.contains("username") || k.contains("displayname") {
        return pseudonym("user", value);
    }
    // Room ids hash to a stable pseudonym.
    if k.contains("room") {
        return pseudonym("room", value);
    }
    // Email addresses never leave the process.
    if k.contains("email") || contains_email(value) {
        return "[REDACTED_EMAIL]".to_owned();
    }
    // Full media URLs collapse to scheme://host[:port].
    if let Some(host) = host_of_url(value) {
        return host;
    }
    value.to_owned()
}

fn pseudonym(kind: &str, value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    let hex: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("{kind}:{hex}")
}

fn redact_proxy_path(value: &str) -> String {
    let marker = "/api/media/proxy/";
    let Some(start) = value.find(marker) else {
        return value.to_owned();
    };
    let after = &value[start + marker.len()..];
    let end = after.find('/').unwrap_or(after.len());
    format!("{}{marker}[REDACTED]{}", &value[..start], &after[end..])
}

fn contains_email(value: &str) -> bool {
    value.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| c.is_ascii_punctuation() && c != '@');
        match token.split_once('@') {
            Some((local, domain)) => {
                !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
            }
            None => false,
        }
    })
}

fn host_of_url(value: &str) -> Option<String> {
    let url = url::Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

/// Whether OTLP export is configured (endpoint set and non-blank).
#[must_use]
pub fn is_enabled(cfg: &ServeConfig) -> bool {
    cfg.otlp_enabled()
}

/// Installed exporters; dropping flushes the batch pipelines.
pub struct TelemetryGuard {
    tracer_provider: SdkTracerProvider,
    logger_provider: SdkLoggerProvider,
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        let _ = self.tracer_provider.shutdown();
        let _ = self.logger_provider.shutdown();
    }
}

/// Install the base fmt subscriber. Called on every path out of [`init`]
/// so stdout logging never depends on OTel config.
fn install_base(cfg: &ServeConfig) {
    let _ = tracing_subscriber::registry()
        .with(cfg.parse_log_filter())
        .with(tracing_subscriber::fmt::layer())
        .try_init();
}

/// Install fmt logging plus, when enabled, the OTel span layer and the
/// event-to-OTel-logs bridge. `None` (telemetry OFF) touches no network.
/// The log filter comes from `BAKASYNC_LOG` (see [`ServeConfig`]).
#[must_use]
pub fn init(cfg: &ServeConfig) -> Option<TelemetryGuard> {
    let endpoint = match cfg.otlp_endpoint() {
        Some(endpoint) => endpoint,
        None => {
            install_base(cfg);
            return None;
        }
    };
    let service = cfg.otel_service_name.trim();
    let service = if service.is_empty() {
        "bakasync"
    } else {
        service
    };
    let resource = Resource::builder()
        .with_attributes(vec![KeyValue::new("service.name", service.to_owned())])
        .build();

    let span_exporter = match SpanExporter::builder()
        .with_http()
        .with_endpoint(otlp_signal_url(&endpoint, "/v1/traces"))
        .with_headers(cfg.otlp_headers().into_iter().collect())
        .build()
    {
        Ok(exporter) => exporter,
        Err(_) => {
            install_base(cfg);
            return None;
        }
    };
    let tracer_provider = SdkTracerProvider::builder()
        .with_batch_exporter(span_exporter)
        .with_resource(resource.clone())
        .build();
    opentelemetry::global::set_tracer_provider(tracer_provider.clone());
    let tracer = opentelemetry::global::tracer("bakasync");
    let otel_layer = tracing_opentelemetry::layer().with_tracer(tracer);

    let log_exporter = match LogExporter::builder()
        .with_http()
        .with_endpoint(otlp_signal_url(&endpoint, "/v1/logs"))
        .with_headers(cfg.otlp_headers().into_iter().collect())
        .build()
    {
        Ok(exporter) => exporter,
        Err(_) => {
            install_base(cfg);
            return None;
        }
    };
    let logger_provider = SdkLoggerProvider::builder()
        .with_batch_exporter(log_exporter)
        .with_resource(resource)
        .build();
    let bridge = OtelLogBridge {
        logger: logger_provider.logger("bakasync"),
    };

    opentelemetry::global::set_text_map_propagator(
        opentelemetry_sdk::propagation::TraceContextPropagator::new(),
    );
    // Combined subscriber keeps the log format identical on or off.
    let filter = cfg.parse_log_filter();
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .with(otel_layer)
        .with(bridge)
        .try_init();
    Some(TelemetryGuard {
        tracer_provider,
        logger_provider,
    })
}

/// `tracing` event → OTel log record bridge (`/v1/logs`). Attributes pass
/// through [`redact`]; the SDK attaches the active span ids on `emit`.
struct OtelLogBridge {
    logger: SdkLogger,
}

impl<S> tracing_subscriber::Layer<S> for OtelLogBridge
where
    S: tracing::Subscriber,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        let body = visitor
            .fields
            .iter()
            .find(|(k, _)| k == "message")
            .map(|(_, v)| redact("message", v))
            .unwrap_or_else(|| event.metadata().target().to_owned());
        let mut record = self.logger.create_log_record();
        let now = std::time::SystemTime::now();
        record.set_timestamp(now);
        record.set_observed_timestamp(now);
        let level = *event.metadata().level();
        let (number, text) = match level {
            tracing::Level::ERROR => (Severity::Error, "ERROR"),
            tracing::Level::WARN => (Severity::Warn, "WARN"),
            tracing::Level::INFO => (Severity::Info, "INFO"),
            tracing::Level::DEBUG => (Severity::Debug, "DEBUG"),
            tracing::Level::TRACE => (Severity::Trace, "TRACE"),
        };
        record.set_severity_number(number);
        record.set_severity_text(text);
        record.set_body(opentelemetry::logs::AnyValue::String(body.into()));
        let attrs: Vec<(opentelemetry::Key, opentelemetry::logs::AnyValue)> = visitor
            .fields
            .iter()
            .filter(|(k, _)| k != "message")
            .map(|(k, v)| {
                (
                    opentelemetry::Key::new(k.clone()),
                    opentelemetry::logs::AnyValue::String(redact(k, v).into()),
                )
            })
            .collect();
        record.add_attributes(attrs);
        // The SDK attaches the current OTel span's trace/span ids on `emit`
        // when a span is active, so log records correlate with traces.
        self.logger.emit(record);
    }
}

#[derive(Default)]
struct FieldVisitor {
    fields: Vec<(String, String)>,
}

impl tracing::field::Visit for FieldVisitor {
    fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
        self.fields.push((f.name().to_owned(), format!("{v:?}")));
    }
    fn record_str(&mut self, f: &tracing::field::Field, v: &str) {
        self.fields.push((f.name().to_owned(), v.to_owned()));
    }
}

/// Axum middleware: one `http.server` span per request carrying the method,
/// the matched route template (or `unknown`, never the raw path), and status.
pub async fn http_span_middleware(req: Request, next: Next) -> Response {
    use tracing::Instrument as _;
    let method = req.method().to_string();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_owned())
        .unwrap_or_else(|| "unknown".to_owned());
    let span = tracing::info_span!("http.server", http_method = %method, http_route = %route);
    let response = next.run(req).instrument(span.clone()).await;
    span.record("http_status", response.status().as_u16());
    response
}

/// One span per inbound WS message (type only, never payload); dispatch
/// records the outcome (`ok`, nack code, `queue_full`) into `ws_outcome`.
pub fn ws_message_span(msg_type: &str) -> tracing::Span {
    tracing::info_span!(
        "ws.inbound",
        ws_message_type = %msg_type,
        ws_outcome = tracing::field::Empty
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_without_endpoint() {
        use clap::Parser as _;
        let cli = crate::config::Cli::try_parse_from([
            "bakasync",
            "--valkey-url",
            "redis://localhost:6379",
        ])
        .unwrap();
        let cfg = cli.serve;
        assert!(!is_enabled(&cfg));
        assert!(init(&cfg).is_none());
    }

    #[test]
    fn redact_secrets() {
        for key in [
            "userSecret",
            "joinPassword",
            "password",
            "token",
            "proxyToken",
            "session",
            "cookie",
            "viewerCapabilities",
            "capabilities",
        ] {
            assert_eq!(redact(key, "s3cret-value"), "[REDACTED]", "{key}");
        }
    }

    #[test]
    fn redact_proxy_token_path() {
        let out = redact("path", "/api/media/proxy/abc123token/seg/file.m3u8");
        assert!(!out.contains("abc123token"), "{out}");
        assert!(out.contains("[REDACTED]"), "{out}");
        assert!(out.contains("/api/media/proxy/"), "{out}");
    }

    #[test]
    fn redact_media_url_to_host() {
        assert_eq!(
            redact("mediaUrl", "https://cdn.example.com:8080/x/y.m3u8?token=z"),
            "https://cdn.example.com:8080"
        );
        assert_eq!(
            redact("url", "http://example.com/a/b?x=1"),
            "http://example.com"
        );
        // Query strings and embedded tokens never leave the process.
        assert_eq!(
            redact("src", "https://media.example.com/v/a.mp4?sig=abc&exp=9"),
            "https://media.example.com"
        );
    }

    #[test]
    fn redact_email_username_room_user() {
        assert_eq!(redact("email", "a@b.com"), "[REDACTED_EMAIL]");
        assert_eq!(
            redact("note", "contact alice@example.com please"),
            "[REDACTED_EMAIL]"
        );
        let user = redact("username", "alice");
        assert!(user.starts_with("user:") && user.len() == 13, "{user}");
        assert_eq!(redact("username", "alice"), redact("userId", "alice"));
        // Key-spelling variants hash to the same stable pseudonym.
        assert_eq!(redact("displayName", "alice"), user);
        assert_ne!(redact("username", "alice"), redact("username", "bob"));
        let room = redact("roomId", "room-9");
        assert!(room.starts_with("room:") && room.len() == 13, "{room}");
    }

    #[test]
    fn redact_passthrough() {
        assert_eq!(redact("http_method", "POST"), "POST");
        assert_eq!(redact("http_route", "/api/health"), "/api/health");
    }
}
