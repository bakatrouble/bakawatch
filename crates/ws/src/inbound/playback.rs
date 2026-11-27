use tokio::sync::mpsc;

use bakawatch_schema::shared::FanoutEvent;

use super::{SocketState, send_values};
use crate::WsState;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::dispatch::snapshot::build_snapshot_message;
use bakawatch_realtime::room::store::RoomStateUpdateError;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::playback;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::shared::{PlaybackCommand, PlaybackOp};
use bakawatch_schema::ws::ClientMessage;

/// The updated room state and whether the command changed anything.
struct UpdatedRoom {
    state: RoomState,
    changed: bool,
}

/// The nack code for a failed room-state update.
fn update_error_code<E>(err: &RoomStateUpdateError<E>) -> &'static str {
    match err {
        RoomStateUpdateError::Mutate(_) => "invalid_payload",
        RoomStateUpdateError::NotFound => "room_not_found",
        _ => "internal",
    }
}

/// Log a persisted playback command with its room and revision.
fn log_playback(op: PlaybackOp, room: &str, revision: u64) {
    tracing::debug!(
        op = ?op,
        room = %bakawatch_telemetry::redact::redact("roomId", room),
        revision = revision,
        "playback command"
    );
}

impl SocketState {
    /// The command's room: the envelope slug, else the first joined room.
    fn command_room(&self, msg: &ClientMessage) -> Option<String> {
        msg.room_slug()
            .or_else(|| self.rooms.iter().next().cloned())
    }
}

impl WsState {
    /// Apply the command under the room's CAS loop; the `Err` value is the nack
    /// code of the first refusal.
    async fn apply_update(
        &self,
        room: &str,
        msg: &ClientMessage,
        actor: &str,
        now: i64,
        limit: u32,
    ) -> Result<UpdatedRoom, &'static str> {
        let updated = self
            .backend()
            .update_room(room, |room_state| {
                let cmd = PlaybackCommand::try_from(msg).map_err(|_| "invalid_payload")?;
                Ok::<bool, &'static str>(playback::apply_command(
                    room_state, &cmd, actor, now, limit,
                ))
            })
            .await;
        match updated {
            Ok((room_state, changed)) => Ok(UpdatedRoom {
                state: room_state,
                changed,
            }),
            Err(err) => Err(update_error_code(&err)),
        }
    }
}

impl WsState {
    /// Run a playback command: load the room, apply the pure mutation,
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
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &ClientMessage,
        op: PlaybackOp,
    ) -> bool {
        let Some(room) = sock.command_room(msg) else {
            return send_values(out_tx, vec![error_event("invalid_payload", None)]).await;
        };
        // Post-gate sockets joined with an identity, so this is only empty for
        // paths the gate already rejected (which never reach this handler).
        let actor = sock.user_id.clone().unwrap_or_default();
        let now = now_ms();
        let serve = self.serve_config();
        // The message already parsed once at the transport; only the range
        // checks can still fail, nacking `invalid_payload` the same way.
        // reads did. The room lookup still runs first in each branch below so
        // `room_not_found` keeps its precedence over `invalid_payload`.
        let updated = match self
            .apply_update(&room, msg, &actor, now, serve.room_action_log_limit)
            .await
        {
            Ok(updated) => updated,
            Err(code) => return send_values(out_tx, vec![error_event(code, None)]).await,
        };
        if !updated.changed {
            // Already in the requested state: nothing to announce to the room.
            // The sender gets the current control so a stale view self-corrects.
            tracing::debug!(op = ?op, "playback command was a no-op");
            return send_values(out_tx, vec![playback::control_event(&updated.state, now)]).await;
        }
        self.fanout().publish(FanoutEvent::room(
            &room,
            playback::control_event(&updated.state, now),
        ));
        self.fanout().publish(FanoutEvent::room(
            &room,
            build_snapshot_message(&updated.state, serve.youtube_iframe_default),
        ));
        log_playback(op, &room, updated.state.revision);
        true
    }
}
