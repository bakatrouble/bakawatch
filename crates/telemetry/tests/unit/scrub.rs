use std::time::SystemTime;

use bakawatch_telemetry::scrub::*;
use sentry::protocol::{Event, Exception, Log, LogAttribute, LogLevel, Map, Value};

fn log(body: &str, attributes: &[(&str, &str)]) -> Log {
    Log {
        level: LogLevel::Info,
        body: body.to_owned(),
        trace_id: None,
        timestamp: SystemTime::now(),
        severity_number: None,
        attributes: attributes
            .iter()
            .map(|(key, value)| ((*key).to_owned(), LogAttribute::from(*value)))
            .collect(),
    }
}

#[test]
fn log_attributes_are_redacted_under_their_own_key() {
    let out = scrub_log(log(
        "joined",
        &[
            ("userSecret", "hunter2"),
            ("username", "alice"),
            ("room", "tidy-otter"),
            ("media", "https://cdn.example/a/b.m3u8?sig=1"),
        ],
    ))
    .expect("kept");
    let text = |key: &str| match &out.attributes[key].0 {
        Value::String(text) => text.clone(),
        other => panic!("not a string: {other:?}"),
    };
    assert_eq!(text("userSecret"), "[REDACTED]");
    assert!(text("username").starts_with("user:"));
    assert_eq!(text("room"), "tidy-otter");
    assert_eq!(text("media"), "https://cdn.example");
}

#[test]
fn log_body_email_is_redacted() {
    let out = scrub_log(log("mail sent to a@b.example", &[])).expect("kept");
    assert_eq!(out.body, "[REDACTED_EMAIL]");
}

#[test]
fn event_text_extra_and_tags_are_redacted() {
    let mut event = Event {
        message: Some("failed for a@b.example".to_owned()),
        ..Default::default()
    };
    event.exception.values.push(Exception {
        ty: "Error".to_owned(),
        value: Some("boom a@b.example".to_owned()),
        ..Default::default()
    });
    let mut extra = Map::new();
    extra.insert("token".to_owned(), Value::String("abc".to_owned()));
    extra.insert(
        "nested".to_owned(),
        serde_json::json!({ "password": "pw", "room": "tidy-otter" }),
    );
    event.extra = extra;
    event.tags.insert("username".to_owned(), "alice".to_owned());
    let out = scrub_event(event).expect("kept");
    assert_eq!(out.message.as_deref(), Some("[REDACTED_EMAIL]"));
    assert_eq!(
        out.exception.values[0].value.as_deref(),
        Some("[REDACTED_EMAIL]")
    );
    assert_eq!(out.extra["token"], Value::String("[REDACTED]".to_owned()));
    assert_eq!(out.extra["nested"]["password"], "[REDACTED]");
    assert_eq!(out.extra["nested"]["room"], "tidy-otter");
    assert!(out.tags["username"].starts_with("user:"));
}
