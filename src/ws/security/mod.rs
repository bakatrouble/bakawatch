//! Participant role updates over WS (`PLAN.md` §2.3, §2.4).
//!
//! `participant:role:update {userId, role}` is owner-only (gated in
//! [`crate::realtime::gate`] before this handler runs; the handler re-checks
//! the caller's role below). The handler applies the pure
//! [`crate::realtime::room_security`] mutation, persists the room, and fans
//! out `room:snapshot` plus `room:admission:changed` (built by
//! [`crate::realtime::dispatch::s2c::admission_changed_event`], carrying the
//! post-change `admissionVersion`) to the whole room. Success answers nothing
//! directly — like playback, the sender learns the new state through the
//! fan-out. Bad input nacks `invalid_payload`; unknown rooms nack
//! `room_not_found`; a role target that is not a participant nacks
//! `target_not_in_room`; editing the owner's own entry nacks
//! `cannot_change_owner`.
//!
//! Room settings (passwords, default role, YouTube IFrame, display name,
//! slug) moved to `PATCH /api/rooms/{id}/settings`; the old WS message
//! types no longer exist.

use serde_json::Value;
use tokio::sync::mpsc;

use super::{
    FanoutEvent, RoomBackend, WsState,
    inbound::{InboundEnvelope, SocketState},
};
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::s2c::admission_changed_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::state::{Role, RoomState, now_ms};
use crate::realtime::{ParticipantRoleError, set_participant_role};
use crate::ws::schema::c2s_room::ParticipantRoleUpdateMessage;

/// `room:error` code when the role target is not a participant.
pub const TARGET_NOT_IN_ROOM_CODE: &str = "target_not_in_room";
/// `room:error` code when the role target is the room owner itself.
pub const CANNOT_CHANGE_OWNER_CODE: &str = "cannot_change_owner";

/// Apply one participant role change to an in-memory room state.
/// `Err(code)` is the `room:error` code to nack: `invalid_payload` for a
/// missing/bad `userId` or an unknown role value; `target_not_in_room` for
/// a non-participant target; `cannot_change_owner` for the owner's own
/// entry.
fn apply_role_update(
    state: &mut RoomState,
    msg: &ParticipantRoleUpdateMessage,
) -> Result<(), &'static str> {
    let target_id = msg
        .user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("invalid_payload")?;
    let role = msg.role.ok_or("invalid_payload")?;
    set_participant_role(state, target_id, role, now_ms()).map_err(|e| match e {
        ParticipantRoleError::UnknownParticipant => TARGET_NOT_IN_ROOM_CODE,
        ParticipantRoleError::CannotChangeOwner => CANNOT_CHANGE_OWNER_CODE,
    })
}

/// Fan out the post-change snapshot plus the admission notice. The
/// admission notice version only moves for admission changes
/// (passwords, default role); the role path still sends it so the in-flight
/// send resolves, like the other mutations did.
fn publish_role_changed(state: &WsState, room: &str, room_state: &RoomState) {
    state.fanout().publish(FanoutEvent::room(
        room,
        build_snapshot_value(room_state, state.serve_config().youtube_iframe_default),
    ));
    state
        .fanout()
        .publish(FanoutEvent::room(room, admission_changed_event(room_state)));
}

async fn nack(out_tx: &mpsc::Sender<axum::extract::ws::Message>, code: &str) -> bool {
    use axum::extract::ws::Message;
    out_tx
        .try_send(Message::Text(error_event(code, None).to_string().into()))
        .is_ok()
}

/// Run a `participant:role:update` command: check the owner role, decode
/// through the `ws::schema` struct (a shape violation nacks
/// `invalid_payload`), apply, persist, and fan out `room:snapshot` +
/// `room:admission:changed` to the room.
pub async fn handle_room_security(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let room = envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return nack(out_tx, "invalid_payload").await;
    };
    // Defense in depth: the dispatch gate already restricts this op to
    // owners, but the handler re-checks the caller's room role so a direct
    // call can never mutate.
    if sock.role != Role::Owner {
        return nack(out_tx, crate::realtime::gate::UNAUTHORIZED_CODE).await;
    }
    // Decode through the `ws::schema` struct: a shape violation nacks
    // `invalid_payload`, like the earlier field reads did. The room lookup
    // and the role check above still run first, so their codes keep
    // precedence.
    let msg: ParticipantRoleUpdateMessage = match serde_json::from_value(envelope.wire_value()) {
        Ok(msg) => msg,
        Err(_) => return nack(out_tx, "invalid_payload").await,
    };
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return nack(out_tx, "room_not_found").await;
            };
            if let Err(code) = apply_role_update(room_state, &msg) {
                return nack(out_tx, code).await;
            }
            publish_role_changed(state, &room, room_state);
            guard.commit_fake_write(&room);
            true
        }
        RoomBackend::Live(store) => {
            let mut room_state = match store.get_room_state(&room).await {
                Ok(Some(saved)) => saved,
                Ok(None) => return nack(out_tx, "room_not_found").await,
                Err(_) => return nack(out_tx, "internal").await,
            };
            if let Err(code) = apply_role_update(&mut room_state, &msg) {
                return nack(out_tx, code).await;
            }
            if store.put_room_state(&room_state).await.is_err() {
                return nack(out_tx, "internal").await;
            }
            publish_role_changed(state, &room, &room_state);
            true
        }
        RoomBackend::Disabled => nack(out_tx, "internal").await,
    }
}
