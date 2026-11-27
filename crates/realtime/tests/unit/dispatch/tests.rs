use bakawatch_realtime::dispatch::*;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::ws::ServerMessage;

#[test]
fn presence_cadence_with_fake_clock() {
    // First tick always emits.
    assert!(should_emit_presence_batch(1_000, None));
    // Inside the window: silent.
    assert!(!should_emit_presence_batch(1_000, Some(1_000)));
    assert!(!should_emit_presence_batch(1_249, Some(1_000)));
    // At and past the cadence: emit.
    assert!(should_emit_presence_batch(1_250, Some(1_000)));
    assert!(should_emit_presence_batch(9_999, Some(1_000)));
    // Backwards clock: silent.
    assert!(!should_emit_presence_batch(500, Some(1_000)));
}

#[test]
fn presence_batch_envelope_shape() {
    use bakawatch_schema::room::PresenceFields;
    use bakawatch_schema::room::Role;
    use bakawatch_schema::shared::PresenceEntry;
    let entry = PresenceEntry {
        user_id: "u1".to_owned(),
        role: Role::Guest,
        username: None,
        connected_at: from_unix_millis(10),
        presence: PresenceFields {
            paused: false,
            loading: false,
            loading_since_ms: 0,
            error: None,
            current_time_ms: 0.0,
            updated_at: 10,
            preferences: std::collections::HashMap::default(),
        },
    };
    let event = presence_batch_event("room-1", vec![entry]);
    assert_eq!(event.message_type(), "presence:batch");
    assert_eq!(event.room_id(), Some("room-1"));
    let ServerMessage::PresenceBatch(batch) = event else {
        panic!("expected presence:batch");
    };
    assert_eq!(batch.payload.entries[0].user_id, "u1");
}
