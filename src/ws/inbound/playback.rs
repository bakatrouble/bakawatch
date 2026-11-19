use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, RoomBackend, WsState};
use super::{InboundEnvelope, SocketState, send_values};
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::playback::{self, PlaybackOp};
use crate::realtime::state::now_ms;
use crate::realtime::store::{RoomStateUpdateError, room_state_update};

/// Run a playback command (T11): load the room, apply the pure mutation,
/// persist, and fan out `room:control` plus `room:snapshot` on the room
/// fan-out. The snapshot carries the action log, so the log tab sees
/// play/pause/seek/rate entries as they happen, like playlist changes do.
/// The gate and the WS buckets already ran in [`Router::route`]; only
/// validation (`invalid_payload`), unknown rooms (`room_not_found`), and
/// store failures (`internal`) can still nack here. Success answers nothing
/// directly — the sender learns the new state through the fanned-out
/// `room:control`, like every other member.
pub(super) async fn handle_playback(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
    op: PlaybackOp,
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
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    // Post-gate sockets joined with an identity, so this is only empty for
    // paths the gate already rejected (which never reach this handler).
    let actor = sock.user_id.clone().unwrap_or_default();
    let now = now_ms();
    let serve = state.serve_config();
    let limit = serve.room_action_log_limit;
    let youtube_iframe_default = serve.youtube_iframe_default;
    let payload = envelope.payload();
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return send_values(out_tx, &[error_event("room_not_found", None)]).await;
            };
            if playback::apply_op(room_state, op, &payload, &actor, now, limit).is_err() {
                return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
            }
            let control = playback::control_event(room_state, now);
            tracing::debug!(op = ?op, room = %crate::telemetry::redact("roomId", &room), revision = room_state.revision, "playback command");
            state.fanout().publish(FanoutEvent::room(&room, control));
            state.fanout().publish(FanoutEvent::room(
                &room,
                build_snapshot_value(room_state, youtube_iframe_default),
            ));
            guard.commit_fake_write(&room);
            true
        }
        RoomBackend::Live(store) => {
            let updated = room_state_update(store, &room, |room_state| {
                playback::apply_op(room_state, op, &payload, &actor, now, limit)
            })
            .await;
            let room_state = match updated {
                Ok((saved, ())) => saved,
                Err(RoomStateUpdateError::Mutate(_)) => {
                    return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
                }
                Err(RoomStateUpdateError::NotFound) => {
                    return send_values(out_tx, &[error_event("room_not_found", None)]).await;
                }
                Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
            };
            state.fanout().publish(FanoutEvent::room(
                &room,
                playback::control_event(&room_state, now),
            ));
            state.fanout().publish(FanoutEvent::room(
                &room,
                build_snapshot_value(&room_state, youtube_iframe_default),
            ));
            tracing::debug!(op = ?op, room = %crate::telemetry::redact("roomId", &room), revision = room_state.revision, "playback command");
            true
        }
        RoomBackend::Disabled => send_values(out_tx, &[error_event("internal", None)]).await,
    }
}
