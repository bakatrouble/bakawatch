//! Redaction hooks for the Sentry client: `before_send` for error events and
//! `before_send_log` for structured logs.
//!
//! Transactions have no hook in the SDK, so span fields are redacted where
//! each span is created (see [`crate::http_span`] and [`crate::ws_span`]).

use sentry::protocol::{Event, Log, Value};

use crate::redact::redact;

/// Redact every string under `key`, recursing into objects and arrays. An
/// object member is redacted under its own key.
fn scrub_value(key: &str, value: &mut Value) {
    match value {
        Value::String(text) => *text = redact(key, text),
        Value::Object(members) => {
            for (member, inner) in members.iter_mut() {
                scrub_value(member, inner);
            }
        }
        Value::Array(items) => {
            for item in items {
                scrub_value(key, item);
            }
        }
        _ => {}
    }
}

/// Redact a structured log: its body as a message and every attribute under
/// its own key.
#[must_use]
pub fn scrub_log(mut log: Log) -> Option<Log> {
    log.body = redact("message", &log.body);
    for (key, attribute) in &mut log.attributes {
        scrub_value(key, &mut attribute.0);
    }
    Some(log)
}

/// Redact an error event: messages, exception texts, extra data and tags.
#[must_use]
pub fn scrub_event(mut event: Event<'static>) -> Option<Event<'static>> {
    if let Some(message) = event.message.as_mut() {
        *message = redact("message", message);
    }
    if let Some(entry) = event.logentry.as_mut() {
        entry.message = redact("message", &entry.message);
        for param in &mut entry.params {
            scrub_value("message", param);
        }
    }
    for exception in &mut event.exception.values {
        if let Some(text) = exception.value.as_mut() {
            *text = redact("message", text);
        }
    }
    for (key, value) in &mut event.extra {
        scrub_value(key, value);
    }
    for (key, value) in &mut event.tags {
        *value = redact(key, value);
    }
    Some(event)
}
