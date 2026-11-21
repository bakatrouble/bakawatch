//! `participant:update`, `seek:preview`, `viewer:media:preferences` (SYNC-94/95/96).
//!
//! Presence heartbeat, live seek indicator, and per-viewer per-item choice.
//! The gate and the WS buckets already ran in the router; only validation
//! (`invalid_payload`), unknown rooms (`room_not_found`), and store failures
//! (`internal`) can still nack here. Success answers nothing directly except
//! through fan-out: `participant:update` fans out `presence:batch`,
//! `seek:preview` fans out `room:control` (the anchor never moves), and
//! `viewer:media:preferences` fans out nothing (the sender's choice is
//! private; the next `room:snapshot` carries it anyway).

use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, RoomBackend, WsState};
use super::{InboundEnvelope, SocketState, decode_envelope, send_values};
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::{presence_batch_event, s2c::presence_entries};
use crate::realtime::playback::control_event;
use crate::realtime::presence::{
    PresenceError, apply_participant_update, apply_seek_preview, apply_viewer_preferences,
};
use crate::realtime::state::now_ms;
use crate::realtime::store::{RoomStateUpdateError, room_state_update};
use crate::ws::schema::c2s_media::{
    ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};

/// Resolve the target room: explicit `roomId`, else the socket's joined room.
fn resolve_room(sock: &SocketState, envelope: &InboundEnvelope) -> Option<String> {
    envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned())
}

/// Sender identity for per-`(room, user)` state. Post-gate sockets joined
/// with an identity; an empty id fails the participant check as
/// `invalid_payload` below.
fn actor(sock: &SocketState) -> String {
    sock.user_id.clone().unwrap_or_default()
}

async fn nack(out_tx: &mpsc::Sender<axum::extract::ws::Message>, code: &str) -> bool {
    send_values(out_tx, &[error_event(code, None)]).await
}

/// Run `participant:update`: patch the sender's presence fields, persist,
/// and fan out `presence:batch` with the room's per-user clocks.
pub(super) async fn handle_participant_update(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let Some(room) = resolve_room(sock, envelope) else {
        return nack(out_tx, "invalid_payload").await;
    };
    let actor = actor(sock);
    let now = now_ms();
    // Decode through the `ws::schema` struct after the room lookup so
    // `room_not_found` keeps its old precedence over `invalid_payload`.
    let broadcast = |room_state: &crate::realtime::state::RoomState| {
        state.fanout().publish(FanoutEvent::room(
            &room,
            presence_batch_event(&room, presence_entries(room_state)),
        ));
    };
    // The router dispatched on the envelope type, so the struct decode only
    // validates the shape of the inline fields.
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return nack(out_tx, "room_not_found").await;
            };
            let msg: ParticipantUpdateMessage = match decode_envelope(envelope) {
                Ok(msg) => msg,
                Err(_) => return nack(out_tx, "invalid_payload").await,
            };
            if apply_participant_update(room_state, &actor, &msg, now).is_err() {
                return nack(out_tx, "invalid_payload").await;
            }
            broadcast(room_state);
            guard.commit_fake_write(&room);
            true
        }
        RoomBackend::Live(store) => {
            let updated = room_state_update(store, &room, |room_state| {
                let msg: ParticipantUpdateMessage =
                    decode_envelope(envelope).map_err(|_| PresenceError::InvalidPayload)?;
                apply_participant_update(room_state, &actor, &msg, now)
            })
            .await;
            match updated {
                Ok((saved, ())) => {
                    broadcast(&saved);
                    true
                }
                Err(RoomStateUpdateError::Mutate(_)) => nack(out_tx, "invalid_payload").await,
                Err(RoomStateUpdateError::NotFound) => nack(out_tx, "room_not_found").await,
                Err(_) => nack(out_tx, "internal").await,
            }
        }
        RoomBackend::Disabled => nack(out_tx, "internal").await,
    }
}

/// Run `seek:preview`: set/clear `playback.seekPreview`, persist, and fan
/// out `room:control` like any other playback change.
pub(super) async fn handle_seek_preview(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let Some(room) = resolve_room(sock, envelope) else {
        return nack(out_tx, "invalid_payload").await;
    };
    let actor = actor(sock);
    let now = now_ms();
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return nack(out_tx, "room_not_found").await;
            };
            let msg: SeekPreviewMessage = match decode_envelope(envelope) {
                Ok(msg) => msg,
                Err(_) => return nack(out_tx, "invalid_payload").await,
            };
            if apply_seek_preview(room_state, &actor, &msg, now).is_err() {
                return nack(out_tx, "invalid_payload").await;
            }
            let event = control_event(room_state, now);
            state.fanout().publish(FanoutEvent::room(&room, event));
            guard.commit_fake_write(&room);
            true
        }
        RoomBackend::Live(store) => {
            let updated = room_state_update(store, &room, |room_state| {
                let msg: SeekPreviewMessage =
                    decode_envelope(envelope).map_err(|_| PresenceError::InvalidPayload)?;
                apply_seek_preview(room_state, &actor, &msg, now)
            })
            .await;
            match updated {
                Ok((saved, ())) => {
                    let event = control_event(&saved, now);
                    state.fanout().publish(FanoutEvent::room(&room, event));
                    true
                }
                Err(RoomStateUpdateError::Mutate(_)) => nack(out_tx, "invalid_payload").await,
                Err(RoomStateUpdateError::NotFound) => nack(out_tx, "room_not_found").await,
                Err(_) => nack(out_tx, "internal").await,
            }
        }
        RoomBackend::Disabled => nack(out_tx, "internal").await,
    }
}

/// Run `viewer:media:preferences`: store the sender's per-item choice and
/// persist. Success answers nothing directly and fans out nothing: the
/// choice is private to the viewer.
pub(super) async fn handle_viewer_preferences(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let Some(room) = resolve_room(sock, envelope) else {
        return nack(out_tx, "invalid_payload").await;
    };
    let actor = actor(sock);
    let now = now_ms();
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return nack(out_tx, "room_not_found").await;
            };
            let msg: ViewerMediaPreferencesMessage = match decode_envelope(envelope) {
                Ok(msg) => msg,
                Err(_) => return nack(out_tx, "invalid_payload").await,
            };
            if apply_viewer_preferences(room_state, &actor, &msg, now).is_err() {
                return nack(out_tx, "invalid_payload").await;
            }
            guard.commit_fake_write(&room);
            true
        }
        RoomBackend::Live(store) => {
            let updated = room_state_update(store, &room, |room_state| {
                let msg: ViewerMediaPreferencesMessage =
                    decode_envelope(envelope).map_err(|_| PresenceError::InvalidPayload)?;
                apply_viewer_preferences(room_state, &actor, &msg, now)
            })
            .await;
            match updated {
                Ok(_) => true,
                Err(RoomStateUpdateError::Mutate(_)) => nack(out_tx, "invalid_payload").await,
                Err(RoomStateUpdateError::NotFound) => nack(out_tx, "room_not_found").await,
                Err(_) => nack(out_tx, "internal").await,
            }
        }
        RoomBackend::Disabled => nack(out_tx, "internal").await,
    }
}
