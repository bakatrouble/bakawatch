use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, RoomBackend, WsState};
use super::{InboundEnvelope, SocketState, send_values};
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::playback::{self, PlaybackOp};
use crate::realtime::playback_decode::decode_command;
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
    // Decode through the `ws::schema` struct: a shape violation nacks
    // `invalid_payload`, like the earlier field reads did. The room lookup
    // still runs first in each branch below so `room_not_found` keeps its
    // precedence over `invalid_payload`.
    let wire = envelope.wire_value();
    let msg_type = envelope.msg_type.clone();
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return send_values(out_tx, &[error_event("room_not_found", None)]).await;
            };
            let cmd = match decode_command(&msg_type, &wire) {
                Ok(cmd) => {
                    debug_assert_eq!(cmd.op(), op);
                    cmd
                }
                Err(_) => {
                    return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
                }
            };
            playback::apply_command(room_state, &cmd, &actor, now, limit);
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
            // Decode inside the mutation so the store load still runs
            // first: a missing room nacks `room_not_found` before the
            // payload shape is judged, like the earlier field reads did.
            let updated = room_state_update(store, &room, |room_state| {
                let cmd = decode_command(&msg_type, &wire).map_err(|_| "invalid_payload")?;
                playback::apply_command(room_state, &cmd, &actor, now, limit);
                Ok::<(), &'static str>(())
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
