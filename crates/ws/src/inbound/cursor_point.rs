//! `cursor:point`: the sender's shared pointer on the video.
//!
//! The router already ran the `CURSOR_POINT` bucket; this handler only
//! validates (`invalid_payload`), resolves the room (`room_not_found`), and
//! persists (`internal`). Success fans out `room:control` like the seek
//! preview: the anchor never moves and the revision never bumps.

use tokio::sync::mpsc;

use bakawatch_schema::shared::{CursorPointMessage, FanoutEvent};

use super::{SocketState, send_values};
use crate::WsState;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::room::store::RoomStateUpdateError;
use bakawatch_schema::room::rules::playback::control_event;
use bakawatch_schema::room::rules::presence::PresenceError;
use bakawatch_schema::room::rules::state::now_ms;

async fn nack(out_tx: &mpsc::Sender<axum::extract::ws::Message>, code: &str) -> bool {
    send_values(out_tx, vec![error_event(code, None)]).await
}

impl WsState {
    // Run `cursor:point`: set or clear the sender's pointer, persist, and fan
    // out `room:control`.
    //
    /// @channel /api/ws
    /// Show or move your shared pointer on the video.
    /// Places a labelled marker at normalized `x`/`y` for every viewer; `active:
    /// false` clears it. Never seeks playback.
    /// @tag presence
    /// @send CursorPoint: $CursorPointMessage
    /// @openapi message CursorPoint
    /// name: cursor:point
    pub(crate) async fn handle_cursor_point(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &CursorPointMessage,
    ) -> bool {
        let Some(room) = sock.resolve_room(msg.envelope.room_slug()) else {
            return nack(out_tx, "invalid_payload").await;
        };
        let actor = sock.user_id.clone().unwrap_or_default();
        let now = now_ms();
        let updated = self
            .backend()
            .update_room(&room, |room_state| {
                room_state
                    .apply_cursor_point(&actor, msg, now)
                    .map_err(|_| PresenceError::InvalidPayload)
            })
            .await;
        match updated {
            Ok((saved, ())) => {
                let event = control_event(&saved, now);
                self.fanout().publish(FanoutEvent::room(&room, event));
                true
            }
            Err(RoomStateUpdateError::Mutate(_)) => nack(out_tx, "invalid_payload").await,
            Err(RoomStateUpdateError::NotFound) => nack(out_tx, "room_not_found").await,
            Err(_) => nack(out_tx, "internal").await,
        }
    }
}

impl SocketState {
    /// Resolve the target room: the envelope's `roomId`, else the socket's
    /// joined room.
    pub(super) fn resolve_room(&self, room: Option<String>) -> Option<String> {
        room.or_else(|| self.rooms.iter().next().cloned())
    }
}
