use bakawatch_telemetry::tunnel::*;

const DSN: &str = "https://publickey@sentry.example/2";

fn target() -> TunnelTarget {
    TunnelTarget::new(DSN).expect("a DSN")
}

#[test]
fn only_a_dsn_makes_a_target() {
    assert!(TunnelTarget::new("not a dsn").is_none());
}

#[test]
fn accepts_envelopes_addressed_to_the_project() {
    let envelope = format!("{{\"dsn\":\"{DSN}\"}}\n{{\"type\":\"event\"}}\n{{}}");
    assert!(target().accepts(envelope.as_bytes()));
}

#[test]
fn refuses_other_projects_and_unreadable_headers() {
    let other = r#"{"dsn":"https://publickey@sentry.example/3"}"#;
    assert!(!target().accepts(other.as_bytes()));
    assert!(!target().accepts(br#"{"event_id":"x"}"#));
    assert!(!target().accepts(b"not json\n{}"));
    assert!(!target().accepts(b""));
}

#[test]
fn forwards_to_the_projects_envelope_endpoint() {
    assert_eq!(target().url(), "https://sentry.example/api/2/envelope/");
    assert_eq!(
        target().auth(),
        "Sentry sentry_version=7, sentry_key=publickey"
    );
}
