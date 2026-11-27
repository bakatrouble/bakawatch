use serde_json::json;

use bakawatch_realtime::dispatch::join::*;
use bakawatch_schema::room::Caller;
use bakawatch_schema::ws::ServerMessage;

#[test]
fn ignores_unknown_fields_and_applies_defaults() {
    let payload = parse_join_payload(&json!({
        "roomId": "room-1",
        "userId": "u1",
        "userSecret": "s1",
        "controlToken": "dropped",
        "bogus": 1,
    }))
    .expect("parse");
    assert_eq!(payload.room_id.as_deref(), Some("room-1"));
    assert_eq!(payload.session_kind, SessionKind::Room);
}

#[test]
fn payload_rejects_missing_room_id_type_mismatch() {
    assert!(parse_join_payload(&json!({"roomId": 42})).is_err());
}

#[test]
fn typed_join_decoding_rejects_bad_envelopes() {
    use bakawatch_schema::shared::RoomJoinMessage;
    // A full valid envelope decodes through the struct.
    let valid: RoomJoinMessage = serde_json::from_value(json!({
        "type": "room:join",
        "roomId": "room-1",
        "userId": "u1",
        "userSecret": "s1",
        "sessionKind": "player",
    }))
    .expect("valid join decodes");
    assert_eq!(valid.envelope.room_id.as_deref(), Some("room-1"));
    assert_eq!(valid.session_kind, SessionKind::Player);
    // Each invalid shape fails the struct decode; the transport maps
    // the failure to `room:error` / `invalid_payload` (the message
    // parses once into the typed union).
    for bad in [
        json!({"type": "room:join", "userId": 42}),
        json!({"type": "room:join", "sessionKind": "bogus"}),
        json!({"type": "room:join", "username": 42}),
    ] {
        assert!(
            serde_json::from_value::<RoomJoinMessage>(bad.clone()).is_err(),
            "reject {bad}"
        );
    }
    // A wrongly typed room id reads as absent (the room lookup ignores
    // it); the flow then rejects the join (a wrongly typed room id
    // reads as absent).
    let lenient: RoomJoinMessage = serde_json::from_value(json!({
        "type": "room:join",
        "roomId": 42,
        "userId": "u1",
        "userSecret": "s1",
    }))
    .expect("wrongly typed room id reads as absent");
    assert_eq!(lenient.envelope.room_id, None);
}

#[test]
fn caller_needs_pair_or_session() {
    let bare = JoinPayload::default();
    assert_eq!(
        resolve_caller(&bare, None).unwrap_err(),
        JoinReject::IdentityMismatch
    );
    let account = Caller::Account {
        user_id: "u1".to_owned(),
        site_role: bakawatch_schema::room::caller::SiteRole::User,
    };
    assert!(resolve_caller(&bare, Some(account)).is_ok());
}

#[test]
fn display_field_bounds_reject_overlong_values() {
    // A 65-char username is rejected; 64 passes.
    assert!(!join_display_fields_valid(Some(
        &"u".repeat(JOIN_USERNAME_MAX_CHARS + 1)
    )));
    assert!(join_display_fields_valid(Some(
        &"u".repeat(JOIN_USERNAME_MAX_CHARS)
    )));
    // An absent name is not a length violation.
    assert!(join_display_fields_valid(None));
}

#[test]
fn reject_wire_codes_cover_section_2_3() {
    for (reject, code) in [
        (JoinReject::PasswordRequired, "password_required"),
        (JoinReject::InvalidPassword, "invalid_password"),
        (JoinReject::RoomNotFound, "room_not_found"),
        (JoinReject::InvalidPayload, "invalid_payload"),
        (JoinReject::RateLimited, "rate_limited"),
        (JoinReject::IdentityMismatch, "identity_mismatch"),
    ] {
        assert_eq!(reject.reason(), code);
        let ServerMessage::RoomJoinRejected(notice) = rejected_event(reject, None) else {
            panic!("expected room:join:rejected");
        };
        assert_eq!(notice.payload.reason, code);
        assert!(notice.payload.room_id.is_none());
        let ServerMessage::RoomJoinRejected(notice) = rejected_event(reject, Some("r1")) else {
            panic!("expected room:join:rejected");
        };
        assert_eq!(notice.payload.room_id.as_deref(), Some("r1"));
    }
}
