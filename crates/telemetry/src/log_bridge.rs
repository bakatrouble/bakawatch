//! `tracing` event → OTel log record bridge (`/v1/logs`).

use bakasync_domain::redact::redact;
use opentelemetry::logs::{LogRecord as _, Logger as _, Severity};

/// `tracing` event → OTel log record bridge (`/v1/logs`). Attributes pass
/// through [`redact`]; the SDK attaches the active span ids on `emit`.
pub(crate) struct OtelLogBridge {
    pub(crate) logger: opentelemetry_sdk::logs::SdkLogger,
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
            .map_or_else(
                || event.metadata().target().to_owned(),
                |(_, v)| redact("message", v),
            );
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
