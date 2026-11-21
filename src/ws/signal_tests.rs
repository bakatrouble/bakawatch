use serde_json::{Value, json};

use super::*;
use crate::realtime::dispatch::join::SessionKind;
use crate::realtime::gate;
use crate::realtime::state::{OwnerKind, Participant, Role, add_participant, create_room_state};
use crate::ws::schema::c2s_signal::LocalMediaSignalMessage;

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
    assert_eq!(event["type"], SIGNAL_MESSAGE_TYPE);
    assert_eq!(event["localMediaId"], parsed.local_media_id);
    assert_eq!(event["fromUserId"], "viewer-9");
    assert!(event.get("targetUserId").is_none(), "target is routing");
    assert_eq!(event["signal"]["type"], "offer");
    assert!(event["signal"].get("future").is_none(), "unknown stripped");
}

#[test]
fn legacy_name_decodes_the_same_fields() {
    use crate::ws::schema::c2s_signal::WebrtcSignalLegacyMessage;
    let mut envelope = offer_envelope();
    envelope.as_object_mut().expect("object").insert(
        "type".to_owned(),
        Value::String(SIGNAL_MESSAGE_TYPE_LEGACY.to_owned()),
    );
    let msg: WebrtcSignalLegacyMessage =
        serde_json::from_value(envelope).expect("legacy envelope decodes");
    let parsed = parse_legacy_signal_message(&msg).expect("valid legacy signal");
    assert_eq!(parsed.signal_type, SignalType::Offer);
    assert_eq!(parsed.target_user_id, "provider-1");
    // The S2C echo always uses the canonical name.
    let event = signal_event("room-1", "viewer-9", &parsed);
    assert_eq!(event["type"], SIGNAL_MESSAGE_TYPE);
}

#[test]
fn guest_may_signal_any_session_kind() {
    // Deviation from the T10 matrix: signaling is not room state.
    for name in [SIGNAL_MESSAGE_TYPE, SIGNAL_MESSAGE_TYPE_LEGACY] {
        assert_eq!(gate::op_class_for(name), None, "{name} is never gated");
        for session in [
            SessionKind::Room,
            SessionKind::Player,
            SessionKind::Control,
            SessionKind::Embed,
        ] {
            assert!(
                gate::authorize(session, Role::Guest, name),
                "{session:?} guest"
            );
        }
    }
}

#[tokio::test]
async fn membership_reads_participants_and_stores_nothing() {
    let state = WsState::new();
    let mut room = create_room_state("room-1", "provider-1", OwnerKind::User, 100);
    add_participant(
        &mut room,
        "provider-1",
        Participant::new(Role::Owner, 100),
        100,
    );
    add_participant(
        &mut room,
        "viewer-1",
        Participant::new(Role::Guest, 100),
        100,
    );
    let before = room.structural_revision;
    if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock().await.rooms.insert("room-1".to_owned(), room);
    } else {
        panic!("tests run on the fake backend");
    }
    assert!(target_in_room(&state, "room-1", "provider-1").await);
    assert!(!target_in_room(&state, "room-1", "ghost").await);
    assert!(!target_in_room(&state, "no-room", "provider-1").await);
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        let live = guard.rooms.get("room-1").expect("room kept");
        assert_eq!(live.structural_revision, before, "check writes nothing");
        assert_eq!(guard.rooms.len(), 1, "no room created");
    } else {
        panic!("tests run on the fake backend");
    }
}
