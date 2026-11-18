//! P2P WebRTC signaling passthrough (L02, PLAN §2.3, §2.6, §2.7).
//!
//! C2S `local-media:webrtc:signal {localMediaId, targetUserId, signal}` is
//! validated here and forwarded as S2C `local-media:webrtc:signal
//! {localMediaId, fromUserId, signal}` to the target user's socket only —
//! never fanned out to the room. Nothing is stored (PLAN §4: signals are
//! ephemeral; there is no Valkey key for them).
//!
//! Gate deviation (from the T10 matrix): signaling is allowed for every role
//! in the room, including guests. A viewer must be able to send an offer or
//! answer to the provider, otherwise P2P never starts. The server still
//! checks that the target is a participant of the same room, and the WS
//! bucket (`webrtc:signal`, 60 cells per 20 s, cost 4 per message) runs in
//! [`Router::route`](crate::realtime::dispatch::router::Router) before this
//! handler.

use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{FanoutEvent, RoomBackend, WsState, inbound::SocketState};
use crate::realtime::dispatch::router::error_event;

/// Canonical C2S/S2C message name.
pub const SIGNAL_MESSAGE_TYPE: &str = "local-media:webrtc:signal";
/// Bare name old clients send; accepted like the rate-limit table does.
pub const SIGNAL_MESSAGE_TYPE_LEGACY: &str = "webrtc:signal";
/// `room:error` code when the target is not a participant of the room
/// (including when the room itself is unknown).
pub const TARGET_NOT_IN_ROOM_CODE: &str = "target_not_in_room";
/// Bounds from the old contracts (`schemas.ts` webrtc signal schema).
pub const SDP_MAX_LEN: usize = 256 * 1024;
/// Bounds from the old contracts (`schemas.ts` webrtc signal schema).
pub const CANDIDATE_MAX_LEN: usize = 8 * 1024;
/// Bounds from the old contracts (`schemas.ts` webrtc signal schema).
pub const SDP_MID_MAX_LEN: usize = 64;
/// Bounds from the old contracts (`schemas.ts` webrtc signal schema).
pub const SDP_MLINE_INDEX_MAX: i64 = 64;
/// Identity bound shared with the old `userIdSchema` (1–128 chars).
pub const USER_ID_MAX_LEN: usize = 128;
/// Media id bound: non-empty, room for a uuid and schema growth.
pub const LOCAL_MEDIA_ID_MAX_LEN: usize = 128;

/// The four signal kinds (`schemas.ts`: offer | answer | ice | hangup).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalType {
    Offer,
    Answer,
    Ice,
    Hangup,
}

impl SignalType {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "offer" => Some(Self::Offer),
            "answer" => Some(Self::Answer),
            "ice" => Some(Self::Ice),
            "hangup" => Some(Self::Hangup),
            _ => None,
        }
    }

    /// Wire name for the S2C echo.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Offer => "offer",
            Self::Answer => "answer",
            Self::Ice => "ice",
            Self::Hangup => "hangup",
        }
    }
}

/// A validated C2S signal: who serves which media, who receives it, and the
/// bounded SDP/ICE body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSignal {
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Receiving participant (must be in the same room).
    pub target_user_id: String,
    /// Signal kind.
    pub signal_type: SignalType,
    /// SDP blob, at most 256 KiB.
    pub sdp: Option<String>,
    /// ICE candidate, at most 8 KiB.
    pub candidate: Option<String>,
    /// ICE media id, at most 64 chars.
    pub sdp_mid: Option<String>,
    /// ICE media index, 0–64.
    pub sdp_mline_index: Option<i64>,
}

/// Why a C2S signal was rejected before forwarding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalError {
    /// Shape or bound violation (nacks `invalid_payload`).
    InvalidPayload,
}

fn bounded_str(value: &Value, max: usize) -> Option<String> {
    let text = value.as_str()?;
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > max {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Validate the inline fields of a C2S envelope payload. Unknown fields are
/// ignored; the S2C echo is rebuilt from the known fields only.
pub fn parse_signal_payload(payload: &Value) -> Result<ParsedSignal, SignalError> {
    let local_media_id = payload
        .get("localMediaId")
        .and_then(|v| bounded_str(v, LOCAL_MEDIA_ID_MAX_LEN))
        .ok_or(SignalError::InvalidPayload)?;
    let target_user_id = payload
        .get("targetUserId")
        .and_then(|v| bounded_str(v, USER_ID_MAX_LEN))
        .ok_or(SignalError::InvalidPayload)?;
    let signal = payload
        .get("signal")
        .filter(|v| v.is_object())
        .ok_or(SignalError::InvalidPayload)?;
    let signal_type = signal
        .get("type")
        .and_then(Value::as_str)
        .and_then(SignalType::parse)
        .ok_or(SignalError::InvalidPayload)?;
    let optional = |name: &str, max: usize| match signal.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => bounded_str(value, max)
            .map(Some)
            .ok_or(SignalError::InvalidPayload),
    };
    let sdp = optional("sdp", SDP_MAX_LEN)?;
    let candidate = optional("candidate", CANDIDATE_MAX_LEN)?;
    let sdp_mid = optional("sdpMid", SDP_MID_MAX_LEN)?;
    let sdp_mline_index = match signal.get("sdpMLineIndex") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let index = value.as_i64().ok_or(SignalError::InvalidPayload)?;
            if !(0..=SDP_MLINE_INDEX_MAX).contains(&index) {
                return Err(SignalError::InvalidPayload);
            }
            Some(index)
        }
    };
    Ok(ParsedSignal {
        local_media_id,
        target_user_id,
        signal_type,
        sdp,
        candidate,
        sdp_mid,
        sdp_mline_index,
    })
}

/// S2C `local-media:webrtc:signal {localMediaId, fromUserId, signal}`.
#[must_use]
pub fn signal_event(room_id: &str, from_user_id: &str, parsed: &ParsedSignal) -> Value {
    let mut signal = json!({ "type": parsed.signal_type.as_str() });
    if let Some(sdp) = &parsed.sdp {
        signal["sdp"] = json!(sdp);
    }
    if let Some(candidate) = &parsed.candidate {
        signal["candidate"] = json!(candidate);
    }
    if let Some(mid) = &parsed.sdp_mid {
        signal["sdpMid"] = json!(mid);
    }
    if let Some(index) = parsed.sdp_mline_index {
        signal["sdpMLineIndex"] = json!(index);
    }
    json!({
        "type": SIGNAL_MESSAGE_TYPE,
        "roomId": room_id,
        "localMediaId": parsed.local_media_id,
        "fromUserId": from_user_id,
        "signal": signal,
    })
}

/// Whether `target` is a participant of `room`: read-only over the backend.
/// Unknown rooms and non-participants both report `false` (nacks as
/// `target_not_in_room`). Never writes.
pub async fn target_in_room(state: &WsState, room: &str, target: &str) -> bool {
    match state.backend() {
        RoomBackend::Fake(fake) => fake
            .lock()
            .await
            .rooms
            .get(room)
            .is_some_and(|live| live.participants.contains_key(target)),
        RoomBackend::Live(store) => store
            .get_room_state(room)
            .await
            .ok()
            .flatten()
            .is_some_and(|live| live.participants.contains_key(target)),
        RoomBackend::Disabled => false,
    }
}

async fn reply(out_tx: &mpsc::Sender<axum::extract::ws::Message>, event: Value) -> bool {
    use axum::extract::ws::Message;
    out_tx
        .try_send(Message::Text(event.to_string().into()))
        .is_ok()
}

/// Run a C2S signal: validate, check the target is in the same room, and
/// forward to the target user's socket only. The sender gets a reply solely
/// on rejection (`invalid_payload`, `target_not_in_room`); accepted signals
/// are fire-and-forget. Rate limiting already ran in the router.
pub async fn handle_webrtc_signal(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &super::InboundEnvelope,
) -> bool {
    let payload = envelope.payload();
    let Ok(parsed) = parse_signal_payload(&payload) else {
        return reply(out_tx, error_event("invalid_payload", None)).await;
    };
    let room = payload
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let (Some(room), Some(sender)) = (room, sock.user_id.clone()) else {
        return reply(out_tx, error_event("invalid_payload", None)).await;
    };
    if !target_in_room(state, &room, &parsed.target_user_id).await {
        return reply(out_tx, error_event(TARGET_NOT_IN_ROOM_CODE, None)).await;
    }
    state.fanout().publish(FanoutEvent::room_target(
        &room,
        &parsed.target_user_id,
        signal_event(&room, &sender, &parsed),
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realtime::dispatch::join::SessionKind;
    use crate::realtime::gate;
    use crate::realtime::state::{
        OwnerKind, Participant, Role, add_participant, create_room_state,
    };

    fn offer_payload() -> Value {
        json!({
            "localMediaId": "550e8400-e29b-41d4-a716-446655440000",
            "targetUserId": "provider-1",
            "signal": { "type": "offer", "sdp": "v=0\r\n" },
        })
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
            let parsed = parse_signal_payload(&payload).expect("valid signal");
            assert_eq!(parsed.signal_type, want);
            assert_eq!(parsed.sdp_mline_index, Some(0));
        }
    }

    #[test]
    fn missing_fields_and_bad_type_are_invalid() {
        assert_eq!(
            parse_signal_payload(&json!({})),
            Err(SignalError::InvalidPayload)
        );
        let mut bad = offer_payload();
        bad["signal"] = json!({ "type": "prank" });
        assert_eq!(parse_signal_payload(&bad), Err(SignalError::InvalidPayload));
        for key in ["localMediaId", "targetUserId", "signal"] {
            let mut payload = offer_payload();
            payload.as_object_mut().expect("object").remove(key);
            assert_eq!(
                parse_signal_payload(&payload),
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
                parse_signal_payload(&payload),
                Err(SignalError::InvalidPayload),
                "rejected: {signal}"
            );
        }
        // Boundary values pass.
        let mut payload = offer_payload();
        payload["signal"] =
            json!({ "type": "ice", "sdpMid": "m".repeat(SDP_MID_MAX_LEN), "sdpMLineIndex": 64 });
        assert!(parse_signal_payload(&payload).is_ok());
    }

    #[test]
    fn event_echoes_sender_and_strips_unknown_fields() {
        let mut payload = offer_payload();
        payload["signal"] = json!({ "type": "offer", "sdp": "v=0", "future": true });
        let parsed = parse_signal_payload(&payload).expect("valid");
        let event = signal_event("room-1", "viewer-9", &parsed);
        assert_eq!(event["type"], SIGNAL_MESSAGE_TYPE);
        assert_eq!(event["localMediaId"], parsed.local_media_id);
        assert_eq!(event["fromUserId"], "viewer-9");
        assert!(event.get("targetUserId").is_none(), "target is routing");
        assert_eq!(event["signal"]["type"], "offer");
        assert!(event["signal"].get("future").is_none(), "unknown stripped");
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
}
