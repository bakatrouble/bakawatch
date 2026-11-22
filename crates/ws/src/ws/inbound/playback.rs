use tokio::sync::mpsc;

use super::super::{FanoutEvent, RoomBackend, WsState};
use super::{SocketState, send_values};
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::playback;
use crate::realtime::store::{RoomStateUpdateError, room_state_update};
use crate::ws::schema::ClientMessage;
use crate::ws::schema::c2s_playback::command_from_message;
use bakasync_domain::playback_msg::PlaybackOp;
use bakasync_domain::state::now_ms;

/// Run a playback command (T11): load the room, apply the pure mutation,
/// persist, and fan out `room:control` plus `room:snapshot` on the room
/// fan-out. The snapshot carries the action log, so the log tab sees
/// play/pause/seek/rate entries as they happen, like playlist changes do.
/// The gate and the WS buckets already ran in [`Router::route`]; only
/// validation (`invalid_payload`), unknown rooms (`room_not_found`), and
/// store failures (`internal`) can still nack here. Success answers nothing
/// directly — the sender learns the new state through the fanned-out
/// `room:control`, like every other member.
pub(crate) async fn handle_playback(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &ClientMessage,
    op: PlaybackOp,
) -> bool {
    let room = msg
        .room_slug()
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
    // The message already parsed once at the transport; only the range
    // checks can still fail, nacking `invalid_payload` the same way.
    // reads did. The room lookup still runs first in each branch below so
    // `room_not_found` keeps its precedence over `invalid_payload`.
    match state.backend() {
        #[cfg(any(test, feature = "test-helpers"))]
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return send_values(out_tx, &[error_event("room_not_found", None)]).await;
            };
            let cmd = match command_from_message(msg) {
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
            tracing::debug!(op = ?op, room = %bakasync_domain::redact::redact("roomId", &room), revision = room_state.revision, "playback command");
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
                let cmd = command_from_message(msg).map_err(|_| "invalid_payload")?;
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
            tracing::debug!(op = ?op, room = %bakasync_domain::redact::redact("roomId", &room), revision = room_state.revision, "playback command");
            true
        }
        RoomBackend::Disabled => send_values(out_tx, &[error_event("internal", None)]).await,
    }
}
