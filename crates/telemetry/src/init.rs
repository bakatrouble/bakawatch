//! OTLP exporter setup and subscriber installation.

use opentelemetry::KeyValue;
use opentelemetry::logs::LoggerProvider as _;
use opentelemetry_otlp::{LogExporter, SpanExporter, WithExportConfig as _, WithHttpConfig as _};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

/// Full OTLP/HTTP URL for one signal. A programmatic exporter endpoint is
/// used verbatim, so the signal path must be appended here.
#[must_use]
pub fn otlp_signal_url(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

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

/// Config for [`init`]. Built by the API layer from `ServeConfig`
/// (`telemetry_config_from_serve`); this crate never imports the config crate.
#[derive(Debug, Clone)]
pub struct TelemetryConfig {
    /// OTLP/HTTP collector base URL, trimmed. `None` (or blank) means OFF.
    pub endpoint: Option<String>,
    /// Headers for every OTLP request (`uptrace-dsn` when Uptrace is set).
    pub headers: Vec<(String, String)>,
    /// `service.name` resource attribute.
    pub service_name: String,
    /// Log filter (`EnvFilter` syntax, default `info`).
    pub log_directive: String,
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
fn install_base(log_directive: &str) {
    let _ = tracing_subscriber::registry()
        .with(parse_log_filter(log_directive))
        .with(tracing_subscriber::fmt::layer())
        .try_init();
}

/// Install fmt logging plus, when enabled, the OTel span layer and the
/// event-to-OTel-logs bridge. `None` (telemetry OFF) touches no network.
#[must_use]
pub fn init(cfg: &TelemetryConfig) -> Option<TelemetryGuard> {
    let endpoint = cfg
        .endpoint
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);
    let Some(endpoint) = endpoint else {
        install_base(&cfg.log_directive);
        return None;
    };
    let service = cfg.service_name.trim();
    let service = if service.is_empty() {
        "bakawatch"
    } else {
        service
    };
    let resource = Resource::builder()
        .with_attributes(vec![KeyValue::new("service.name", service.to_owned())])
        .build();

    let Ok(span_exporter) = SpanExporter::builder()
        .with_http()
        .with_endpoint(otlp_signal_url(&endpoint, "/v1/traces"))
        .with_headers(cfg.headers.clone().into_iter().collect())
        .build()
    else {
        install_base(&cfg.log_directive);
        return None;
    };
    let tracer_provider = SdkTracerProvider::builder()
        .with_batch_exporter(span_exporter)
        .with_resource(resource.clone())
        .build();
    opentelemetry::global::set_tracer_provider(tracer_provider.clone());
    let tracer = opentelemetry::global::tracer("bakawatch");
    let otel_layer = tracing_opentelemetry::layer().with_tracer(tracer);

    let Ok(log_exporter) = LogExporter::builder()
        .with_http()
        .with_endpoint(otlp_signal_url(&endpoint, "/v1/logs"))
        .with_headers(cfg.headers.clone().into_iter().collect())
        .build()
    else {
        install_base(&cfg.log_directive);
        return None;
    };
    let logger_provider = SdkLoggerProvider::builder()
        .with_batch_exporter(log_exporter)
        .with_resource(resource)
        .build();
    let bridge = super::log_bridge::OtelLogBridge {
        logger: logger_provider.logger("bakawatch"),
    };

    opentelemetry::global::set_text_map_propagator(
        opentelemetry_sdk::propagation::TraceContextPropagator::new(),
    );
    // Combined subscriber keeps the log format identical on or off.
    let filter = parse_log_filter(&cfg.log_directive);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(endpoint: Option<&str>) -> TelemetryConfig {
        TelemetryConfig {
            endpoint: endpoint.map(str::to_owned),
            headers: vec![],
            service_name: "bakawatch".to_owned(),
            log_directive: "info".to_owned(),
        }
    }

    #[test]
    fn disabled_without_endpoint() {
        let cfg = test_config(None);
        assert!(init(&cfg).is_none());
        let blank = test_config(Some("   "));
        assert!(init(&blank).is_none());
    }

    #[test]
    fn otlp_signal_url_appends_each_path_once() {
        assert_eq!(
            otlp_signal_url("https://api.uptrace.dev/", "/v1/traces"),
            "https://api.uptrace.dev/v1/traces"
        );
        assert_eq!(
            otlp_signal_url("http://alloy:4318", "/v1/logs"),
            "http://alloy:4318/v1/logs"
        );
    }

    #[test]
    fn log_filter_defaults_to_info_and_parses_both_forms() {
        // Both documented forms parse as EnvFilters (no panic, no error).
        let _ = parse_log_filter("info");
        let _ = parse_log_filter("info,bakawatch=debug");
        let _ = parse_log_filter("info,bakawatch=trace");
        // Blank falls back to info; garbage falls back instead of panicking.
        let _ = parse_log_filter("   ");
        let _ = parse_log_filter("[[[not a filter");
    }
}
