use super::*;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::create_room_state;
use bakawatch_store::publish::state_publish_payload;

#[test]
fn room_state_key_holds_the_ephemeral_half() {
    // The live key is the ephemeral half of the record: it is written with a
    // plain SET (no TTL), so a restartless room keeps its playback anchor.
    assert_eq!(keys::room_state("abc"), "room:abc:state");
    let state = create_room_state("abc", "u1", OwnerKind::User, 1);
    let json = serde_json::to_string(&state).expect("serialize");
    let back: RoomState = serde_json::from_str(&json).expect("parse");
    assert_eq!(back, state);
}

#[test]
fn decode_state_message_round_trip() {
    let state = create_room_state("abc", "u1", OwnerKind::User, 1);
    let payload = state_publish_payload(&state);
    let (revision, back) = decode_state_message(&payload).expect("decodes");
    assert_eq!(revision, state.revision);
    assert_eq!(back.expect("inline state"), state);
}

#[test]
fn decode_state_message_null_state_is_revision_only() {
    assert_eq!(
        decode_state_message(r#"{"revision":7,"state":null}"#),
        Some((7, None))
    );
    assert_eq!(decode_state_message(r#"{"revision":7}"#), Some((7, None)));
}

#[test]
fn decode_state_message_malformed_falls_back() {
    // Present-but-corrupt state degrades to a revision-only envelope so
    // the caller does one GET instead of dropping the update. "Corrupt"
    // means valid JSON that is not a RoomState (an object missing its
    // required fields, or a wrong JSON type).
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":{"bogus":true}}"#),
        Some((9, None))
    );
    // A state of the wrong JSON type is corrupt too, not a hard error.
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":"oops"}"#),
        Some((9, None))
    );
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":42}"#),
        Some((9, None))
    );
    // A missing or non-u64 revision carries no envelope at all.
    assert_eq!(decode_state_message(r#"{"state":null}"#), None);
    assert_eq!(
        decode_state_message(r#"{"revision":"9","state":null}"#),
        None
    );
    assert_eq!(
        decode_state_message(r#"{"revision":null,"state":null}"#),
        None
    );
    assert_eq!(
        decode_state_message(r#"{"revision":-1,"state":null}"#),
        None
    );
    assert_eq!(decode_state_message("not json"), None);
    assert_eq!(decode_state_message("null"), None);
    assert_eq!(decode_state_message("[1,2]"), None);
    // Serde structs also accept sequences; a bare array is not an
    // envelope even when its positions look field-shaped.
    assert_eq!(decode_state_message("[7,null]"), None);
    // An envelope that is not valid JSON at all carries nothing.
    assert_eq!(
        decode_state_message(r#"{"revision":9,"state":{not json}}"#),
        None
    );
}
