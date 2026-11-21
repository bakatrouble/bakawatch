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

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;

use super::{FanoutEvent, RoomBackend, WsState, inbound::SocketState};
use crate::realtime::dispatch::router::error_event;
use crate::ws::schema::c2s_signal::SignalBody;
use crate::ws::schema::s2c_media::LocalMediaSignalReceiveMessage;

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
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignalType {
    Offer,
    Answer,
    Ice,
    Hangup,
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

fn bounded_str(raw: &str, max: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > max {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Validate the inline fields of a decoded C2S signal message. Unknown
/// fields were already ignored by the struct decode; the S2C echo is rebuilt
/// from the known fields only.
pub fn parse_signal_message(
    msg: &crate::ws::schema::c2s_signal::LocalMediaSignalMessage,
) -> Result<ParsedSignal, SignalError> {
    parse_signal_fields(&msg.local_media_id, &msg.target_user_id, &msg.signal)
}

/// Validate the inline fields of a decoded legacy C2S signal message.
/// Same shape as the canonical name; the S2C echo always uses the canonical
/// `local-media:webrtc:signal` name.
pub fn parse_legacy_signal_message(
    msg: &crate::ws::schema::c2s_signal::WebrtcSignalLegacyMessage,
) -> Result<ParsedSignal, SignalError> {
    parse_signal_fields(&msg.local_media_id, &msg.target_user_id, &msg.signal)
}

fn parse_signal_fields(
    local_media_id: &str,
    target_user_id: &str,
    signal: &crate::ws::schema::c2s_signal::SignalBody,
) -> Result<ParsedSignal, SignalError> {
    let local_media_id =
        bounded_str(local_media_id, LOCAL_MEDIA_ID_MAX_LEN).ok_or(SignalError::InvalidPayload)?;
    let target_user_id =
        bounded_str(target_user_id, USER_ID_MAX_LEN).ok_or(SignalError::InvalidPayload)?;
    let signal_type = signal.signal_type;
    let optional = |raw: Option<&String>, max: usize| match raw {
        None => Ok(None),
        Some(value) => bounded_str(value, max)
            .map(Some)
            .ok_or(SignalError::InvalidPayload),
    };
    let sdp = optional(signal.sdp.as_ref(), SDP_MAX_LEN)?;
    let candidate = optional(signal.candidate.as_ref(), CANDIDATE_MAX_LEN)?;
    let sdp_mid = optional(signal.sdp_mid.as_ref(), SDP_MID_MAX_LEN)?;
    let sdp_mline_index = match signal.sdp_mline_index {
        None => None,
        Some(index) => {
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
/// Rebuilt from the validated C2S fields with the sender as `fromUserId`;
/// unknown C2S fields are stripped.
#[must_use]
pub fn signal_event(room_id: &str, from_user_id: &str, parsed: &ParsedSignal) -> Value {
    let message = LocalMediaSignalReceiveMessage {
        msg_type: SIGNAL_MESSAGE_TYPE.to_owned(),
        room_id: room_id.to_owned(),
        local_media_id: parsed.local_media_id.clone(),
        from_user_id: from_user_id.to_owned(),
        signal: SignalBody {
            signal_type: parsed.signal_type,
            sdp: parsed.sdp.clone(),
            candidate: parsed.candidate.clone(),
            sdp_mid: parsed.sdp_mid.clone(),
            sdp_mline_index: parsed.sdp_mline_index,
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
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
    use crate::ws::schema::c2s_signal::{LocalMediaSignalMessage, WebrtcSignalLegacyMessage};
    let wire = envelope.wire_value();
    // The bare legacy name carries the same fields; the S2C echo always
    // uses the canonical name.
    let parsed = if envelope.msg_type == SIGNAL_MESSAGE_TYPE_LEGACY {
        serde_json::from_value::<WebrtcSignalLegacyMessage>(wire)
            .map_err(|_| SignalError::InvalidPayload)
            .and_then(|msg| parse_legacy_signal_message(&msg))
    } else {
        serde_json::from_value::<LocalMediaSignalMessage>(wire)
            .map_err(|_| SignalError::InvalidPayload)
            .and_then(|msg| parse_signal_message(&msg))
    };
    let Ok(parsed) = parsed else {
        return reply(out_tx, error_event("invalid_payload", None)).await;
    };
    let room = envelope
        .fields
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
#[path = "signal_tests.rs"]
mod tests;
