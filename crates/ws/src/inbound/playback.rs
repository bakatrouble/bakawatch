use tokio::sync::mpsc;

use bakawatch_schema::shared::FanoutEvent;

use super::{SocketState, send_values};
use crate::WsState;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::dispatch::snapshot::build_snapshot_value;
use bakawatch_realtime::room::playback;
use bakawatch_realtime::room::state::now_ms;
use bakawatch_realtime::room::store::RoomStateUpdateError;
use bakawatch_schema::shared::PlaybackOp;
use bakawatch_schema::ws::ClientMessage;
use bakawatch_schema::ws::client::playback_command_from_message;

/// Run a playback command (T11): load the room, apply the pure mutation,
/// persist, and fan out `room:control` plus `room:snapshot` on the room
/// fan-out. The snapshot carries the action log, so the log tab sees
/// play/pause/seek/rate entries as they happen, like playlist changes do.
/// The gate and the WS buckets already ran in [`Router::route`]; only
/// validation (`invalid_payload`), unknown rooms (`room_not_found`), and
/// store failures (`internal`) can still nack here. Success answers nothing
/// directly — the sender learns the new state through the fanned-out
/// `room:control`, like every other member. A no-op command (already in the
/// requested play/pause state) publishes nothing and answers only the sender
/// with the current `room:control`.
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
    let updated = state
        .backend()
        .update_room(&room, |room_state| {
            let cmd = playback_command_from_message(msg).map_err(|_| "invalid_payload")?;
            debug_assert_eq!(cmd.op(), op);
            Ok::<bool, &'static str>(playback::apply_command(
                room_state, &cmd, &actor, now, limit,
            ))
        })
        .await;
    let (room_state, changed) = match updated {
        Ok((saved, changed)) => (saved, changed),
        Err(RoomStateUpdateError::Mutate(_)) => {
            return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
        }
        Err(RoomStateUpdateError::NotFound) => {
            return send_values(out_tx, &[error_event("room_not_found", None)]).await;
        }
        Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
    };
    if !changed {
        // Already in the requested state: nothing to announce to the room.
        // The sender gets the current control so a stale view self-corrects.
        tracing::debug!(op = ?op, "playback command was a no-op");
        return send_values(out_tx, &[playback::control_event(&room_state, now)]).await;
    }
    state.fanout().publish(FanoutEvent::room(
        &room,
        playback::control_event(&room_state, now),
    ));
    state.fanout().publish(FanoutEvent::room(
        &room,
        build_snapshot_value(&room_state, youtube_iframe_default),
    ));
    tracing::debug!(op = ?op, room = %bakawatch_telemetry::redact::redact("roomId", &room), revision = room_state.revision, "playback command");
    true
}
