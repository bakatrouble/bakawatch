use bakawatch_schema::ws::{ServerMessage, SignalType};
use serde_json::{Value, json};

use bakawatch_realtime::dispatch::join::SessionKind;
use bakawatch_realtime::room::gate;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_schema::ws::LocalMediaSignalMessage;
use bakawatch_ws::WsState;
use bakawatch_ws::signal::*;

fn offer_envelope() -> Value {
    json!({
        "type": "local-media:webrtc:signal",
        "localMediaId": "550e8400-e29b-41d4-a716-446655440000",
        "targetUserId": "provider-1",
        "signal": { "type": "offer", "sdp": "v=0\r\n" },
    })
}

/// Decode the flat envelope through the C2S struct, then validate.
fn decode(payload: &Value) -> Result<ParsedSignal, SignalError> {
    let msg: LocalMediaSignalMessage =
        serde_json::from_value(payload.clone()).map_err(|_| SignalError::InvalidPayload)?;
    parse_signal_message(&msg)
}

fn offer_payload() -> Value {
    offer_envelope()
}

#[test]
fn all_signal_types_parse() {
    for (kind, want) in [
        ("offer", SignalType::Offer),
        ("answer", SignalType::Answer),
        ("ice", SignalType::Ice),
        ("hangup", SignalType::Hangup),
    ] {
        let mut payload = offer_payload();
        payload["signal"] = json!({
            "type": kind, "candidate": "cand-1",
            "sdpMid": "0", "sdpMLineIndex": 0,
        });
        let parsed = decode(&payload).expect("valid signal");
        assert_eq!(parsed.signal_type, want);
        assert_eq!(parsed.sdp_mline_index, Some(0));
    }
}

#[test]
fn missing_fields_and_bad_type_are_invalid() {
    assert_eq!(decode(&json!({})), Err(SignalError::InvalidPayload));
    let mut bad = offer_payload();
    bad["signal"] = json!({ "type": "prank" });
    assert_eq!(decode(&bad), Err(SignalError::InvalidPayload));
    for key in ["localMediaId", "targetUserId", "signal"] {
        let mut payload = offer_payload();
        payload.as_object_mut().expect("object").remove(key);
        assert_eq!(
            decode(&payload),
            Err(SignalError::InvalidPayload),
            "{key} is required"
        );
    }
}

#[test]
fn oversize_fields_are_invalid_payload() {
    let bad = [
        json!({ "type": "offer", "sdp": "x".repeat(SDP_MAX_LEN + 1) }),
        json!({ "type": "ice", "candidate": "y".repeat(CANDIDATE_MAX_LEN + 1) }),
        json!({ "type": "ice", "sdpMid": "m".repeat(SDP_MID_MAX_LEN + 1) }),
        json!({ "type": "ice", "sdpMLineIndex": -1 }),
        json!({ "type": "ice", "sdpMLineIndex": 65 }),
        json!({ "type": "ice", "sdpMLineIndex": 1.5 }),
        json!({ "type": "ice", "sdpMLineIndex": "0" }),
    ];
    for signal in &bad {
        let mut payload = offer_payload();
        payload["signal"] = signal.clone();
        assert_eq!(
            decode(&payload),
            Err(SignalError::InvalidPayload),
            "rejected: {signal}"
        );
    }
    // Boundary values pass.
    let mut payload = offer_payload();
    payload["signal"] =
        json!({ "type": "ice", "sdpMid": "m".repeat(SDP_MID_MAX_LEN), "sdpMLineIndex": 64 });
    assert!(decode(&payload).is_ok());
}

#[test]
fn event_echoes_sender_and_strips_unknown_fields() {
    let mut payload = offer_payload();
    payload["signal"] = json!({ "type": "offer", "sdp": "v=0", "future": true });
    let parsed = decode(&payload).expect("valid");
    let event = signal_event("room-1", "viewer-9", &parsed);
    assert_eq!(event.message_type(), SIGNAL_MESSAGE_TYPE);
    let ServerMessage::LocalMediaSignalReceive(signal) = event else {
        panic!("expected local-media:webrtc:signal");
    };
    assert_eq!(signal.local_media_id, parsed.local_media_id);
    assert_eq!(signal.from_user_id, "viewer-9");
    assert_eq!(signal.signal.signal_type, SignalType::Offer);
    assert_eq!(signal.signal.sdp.as_deref(), Some("v=0"));
    // Unknown fields are stripped: the typed body has no `future`.
    let json = ServerMessage::LocalMediaSignalReceive(signal).into_value();
    assert!(json["signal"].get("future").is_none(), "unknown stripped");
    assert!(
        json.get("targetUserId").is_none(),
        "target is routing, not payload"
    );
}

#[test]
fn guest_may_signal_any_session_kind() {
    // Deviation from the T10 matrix: signaling is not room state.
    assert_eq!(gate::op_class_for(SIGNAL_MESSAGE_TYPE), None);
    for session in [
        SessionKind::Room,
        SessionKind::Player,
        SessionKind::Control,
        SessionKind::Embed,
    ] {
        assert!(
            gate::authorize(session, Role::Guest, SIGNAL_MESSAGE_TYPE),
            "{session:?} guest"
        );
    }
}

#[test]
fn blank_ids_are_invalid_payload() {
    for (key, value) in [
        ("localMediaId", "   ".to_owned()),
        ("localMediaId", "x".repeat(LOCAL_MEDIA_ID_MAX_LEN + 1)),
        ("targetUserId", String::new()),
        ("targetUserId", "y".repeat(USER_ID_MAX_LEN + 1)),
    ] {
        let mut payload = offer_payload();
        payload[key] = json!(value);
        assert_eq!(
            decode(&payload),
            Err(SignalError::InvalidPayload),
            "{key} is bounded and non-blank"
        );
    }
}

async fn test_state() -> WsState {
    WsState::new(bakawatch_realtime::hub::RoomHub::new(
        bakawatch_store::test_helpers::live_store().await,
    ))
}

#[tokio::test]
async fn membership_reads_participants_and_stores_nothing() {
    let state = test_state().await;
    let mut room = create_room_state("room-1", "provider-1", OwnerKind::User, 100);
    add_participant(
        &mut room,
        "provider-1",
        Participant::new(
            Role::Owner,
            bakawatch_schema::instant::from_unix_millis(100),
        ),
        100,
    );
    add_participant(
        &mut room,
        "viewer-1",
        Participant::new(
            Role::Guest,
            bakawatch_schema::instant::from_unix_millis(100),
        ),
        100,
    );
    state
        .hub()
        .store()
        .live
        .put_state(&room)
        .await
        .expect("seed room");
    let before = state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room")
        .revision;
    assert!(target_in_room(&state, "room-1", "provider-1").await);
    assert!(!target_in_room(&state, "room-1", "ghost").await);
    assert!(!target_in_room(&state, "no-room", "provider-1").await);
    let live = state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room kept");
    assert_eq!(live.revision, before, "check writes nothing");
}
