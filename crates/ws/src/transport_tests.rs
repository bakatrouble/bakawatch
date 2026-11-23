use std::sync::{Arc, Mutex};

use tracing_subscriber::layer::{Context, SubscriberExt as _};

/// Captures span fields and recorded values for span-shape assertions.
#[derive(Clone, Default)]
struct FieldProbe {
    seen: Arc<Mutex<Vec<(String, String)>>>,
}

struct ProbeVisitor {
    seen: Arc<Mutex<Vec<(String, String)>>>,
}

impl tracing::field::Visit for ProbeVisitor {
    fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
        self.seen
            .lock()
            .expect("probe")
            .push((f.name().to_owned(), format!("{v:?}")));
    }
    fn record_str(&mut self, f: &tracing::field::Field, v: &str) {
        self.seen
            .lock()
            .expect("probe")
            .push((f.name().to_owned(), v.to_owned()));
    }
}

impl<S> tracing_subscriber::Layer<S> for FieldProbe
where
    S: tracing::Subscriber,
{
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        _id: &tracing::span::Id,
        _ctx: Context<'_, S>,
    ) {
        attrs.record(&mut ProbeVisitor {
            seen: self.seen.clone(),
        });
    }

    fn on_record(
        &self,
        _id: &tracing::span::Id,
        values: &tracing::span::Record<'_>,
        _ctx: Context<'_, S>,
    ) {
        values.record(&mut ProbeVisitor {
            seen: self.seen.clone(),
        });
    }
}

/// Run `f` under the probe subscriber and return the captured fields.
fn span_fields(f: impl FnOnce()) -> Vec<(String, String)> {
    let probe = FieldProbe::default();
    let seen = probe.seen.clone();
    let subscriber = tracing_subscriber::registry().with(probe);
    tracing::subscriber::with_default(subscriber, f);
    seen.lock().expect("probe").clone()
}

#[test]
fn ws_message_span_carries_type_room_and_outcome() {
    let slug = "breathlessly-affable-adjutant";
    let seen = span_fields(|| {
        let span = bakawatch_telemetry::ws_span::ws_message_span("room:join", Some(slug));
        span.record("ws_outcome", "ok");
    });
    assert!(
        seen.iter()
            .any(|(k, v)| k == "ws_message_type" && v == "room:join"),
        "{seen:?}"
    );
    assert!(
        seen.iter().any(|(k, v)| k == "room" && v == slug),
        "{seen:?}"
    );
    assert!(
        seen.iter().any(|(k, v)| k == "ws_outcome" && v == "ok"),
        "{seen:?}"
    );
    // Unknown room leaves the field empty instead of hashing anything.
    let seen = span_fields(|| {
        let span = bakawatch_telemetry::ws_span::ws_message_span("room:join", None);
        span.record("ws_outcome", "ok");
    });
    assert!(
        seen.iter().all(|(k, _)| k != "room"),
        "room must stay empty when unknown: {seen:?}"
    );
}
