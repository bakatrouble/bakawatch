use bakawatch_ws::transport::heartbeat::*;

#[test]
fn clock_message_has_envelope_shape() {
    let value: serde_json::Value =
        serde_json::from_str(&clock_message(1_700_000_000_000, 42)).unwrap();
    assert_eq!(value["type"], "session:clock");
    assert_eq!(value["payload"]["serverNowMs"], 1_700_000_000_000u64);
    assert_eq!(value["payload"]["rttMs"], 42u64);
}

#[test]
fn now_ms_is_plausible() {
    assert!(now_ms() > 1_700_000_000_000);
}
