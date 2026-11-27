//! `cursor:point` tests: typed decode, bounds, sender-only clear, TTL, and
//! the no-revision-bump rule.

use bakawatch_schema::instant::from_unix_millis;
use serde_json::{Value, json};

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::presence::*;
use bakawatch_schema::room::rules::state::{add_participant, remove_participant};
use bakawatch_schema::room::{OwnerKind, Participant, Role, create_room_state};
use bakawatch_schema::shared::CursorPointMessage;

fn room() -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    add_participant(
        &mut state,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(100)),
        100,
    );
    add_participant(
        &mut state,
        "guest-1",
        Participant::new(Role::Guest, from_unix_millis(100)),
        100,
    );
    state
}

fn decode(fields: Value) -> Result<CursorPointMessage, PresenceError> {
    let mut envelope = fields;
    envelope
        .as_object_mut()
        .expect("fields object")
        .insert("type".to_owned(), Value::String("cursor:point".to_owned()));
    serde_json::from_value(envelope).map_err(|_| PresenceError::InvalidPayload)
}

fn point(x: f64, y: f64) -> CursorPointMessage {
    decode(json!({"active": true, "x": x, "y": y})).expect("valid point")
}

fn clear() -> CursorPointMessage {
    decode(json!({"active": false})).expect("valid clear")
}

#[test]
fn point_sets_the_senders_marker_without_moving_anchor_or_revision() {
    let mut state = room();
    let revision = state.revision;
    let anchor = state.playback.timeline_anchor_ms;
    apply_cursor_point(&mut state, "guest-1", &point(0.25, 0.75), 1_000).unwrap();
    let pointer = state.playback.pointers.get("guest-1").expect("set");
    assert_eq!(
        (pointer.x, pointer.y, pointer.updated_at),
        (0.25, 0.75, 1_000)
    );
    assert_eq!(state.revision, revision);
    assert_eq!(state.playback.timeline_anchor_ms, anchor);
}

#[test]
fn bounds_are_inclusive_and_outside_values_are_rejected() {
    let mut state = room();
    apply_cursor_point(&mut state, "guest-1", &point(0.0, 1.0), 1_000).expect("edges ok");
    for (x, y) in [(-0.01, 0.5), (1.01, 0.5), (0.5, -0.01), (0.5, 1.5)] {
        assert_eq!(
            apply_cursor_point(&mut state, "guest-1", &point(x, y), 1_000),
            Err(PresenceError::InvalidPayload),
            "x={x} y={y}"
        );
    }
    let missing = decode(json!({"active": true, "x": 0.5})).expect("decodes");
    assert_eq!(
        apply_cursor_point(&mut state, "guest-1", &missing, 1_000),
        Err(PresenceError::InvalidPayload)
    );
}

#[test]
fn non_participant_is_rejected() {
    let mut state = room();
    assert_eq!(
        apply_cursor_point(&mut state, "stranger", &point(0.5, 0.5), 1_000),
        Err(PresenceError::InvalidPayload)
    );
    assert!(state.playback.pointers.is_empty());
}

#[test]
fn clear_removes_only_the_senders_marker() {
    let mut state = room();
    apply_cursor_point(&mut state, "owner-1", &point(0.1, 0.1), 1_000).unwrap();
    apply_cursor_point(&mut state, "guest-1", &point(0.2, 0.2), 1_000).unwrap();
    apply_cursor_point(&mut state, "guest-1", &clear(), 1_100).unwrap();
    assert!(!state.playback.pointers.contains_key("guest-1"));
    assert!(state.playback.pointers.contains_key("owner-1"));
}

#[test]
fn ttl_drops_an_old_pointer_when_another_viewer_writes() {
    let mut state = room();
    apply_cursor_point(&mut state, "owner-1", &point(0.1, 0.1), 1_000).unwrap();
    let fresh = 1_000 + CURSOR_POINT_TTL_MS;
    apply_cursor_point(&mut state, "guest-1", &point(0.2, 0.2), fresh).unwrap();
    assert!(state.playback.pointers.contains_key("guest-1"));
    assert!(
        state.playback.pointers.contains_key("owner-1"),
        "exactly at the TTL the pointer still counts"
    );
    apply_cursor_point(&mut state, "guest-1", &point(0.3, 0.3), fresh + 1).unwrap();
    assert!(
        !state.playback.pointers.contains_key("owner-1"),
        "older than the TTL is pruned"
    );
}

#[test]
fn leaving_the_room_clears_the_marker() {
    let mut state = room();
    apply_cursor_point(&mut state, "guest-1", &point(0.5, 0.5), 1_000).unwrap();
    remove_participant(&mut state, "guest-1", 1_100);
    assert!(state.playback.pointers.is_empty());
}

#[test]
fn decode_rejects_a_missing_or_mistyped_active_flag() {
    assert!(decode(json!({"x": 0.5, "y": 0.5})).is_err());
    assert!(decode(json!({"active": "yes", "x": 0.5, "y": 0.5})).is_err());
    decode(json!({"active": false})).expect("clear needs no coordinates");
}
