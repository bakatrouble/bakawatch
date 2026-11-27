//! `participant:update`, `seek:preview`, `viewer:media:preferences`.
//!
//! Presence heartbeat, live seek indicator, and per-viewer per-item choice.
//! The gate and the WS buckets already ran in the router; only validation
//! (`invalid_payload`), unknown rooms (`room_not_found`), and store failures
//! (`internal`) can still nack here. Success answers nothing directly except
//! through fan-out: `participant:update` fans out `presence:batch`,
//! `seek:preview` fans out `room:control` (the anchor never moves), and
//! `viewer:media:preferences` fans out nothing (the sender's choice is
//! private; the next `room:snapshot` carries it anyway).

use tokio::sync::mpsc;

use bakawatch_schema::shared::FanoutEvent;

use super::{SocketState, send_values};
use crate::WsState;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::dispatch::{presence_batch_event, s2c::presence_entries};
use bakawatch_realtime::room::playback::control_event;
use bakawatch_realtime::room::presence::{
    PresenceError, apply_participant_update, apply_seek_preview, apply_viewer_preferences,
};
use bakawatch_realtime::room::state::now_ms;
use bakawatch_realtime::room::store::RoomStateUpdateError;
use bakawatch_schema::shared::{
    ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};

/// Resolve the target room: the envelope's `roomId`, else the socket's
/// joined room.
fn resolve_room(sock: &SocketState, room: Option<String>) -> Option<String> {
    room.or_else(|| sock.rooms.iter().next().cloned())
}

async fn nack(out_tx: &mpsc::Sender<axum::extract::ws::Message>, code: &str) -> bool {
    send_values(out_tx, vec![error_event(code, None)]).await
}

// Run `participant:update`: patch the sender's presence fields, persist,
// and fan out `presence:batch` with the room's per-user clocks.
//

// Run `seek:preview`: set/clear `playback.seekPreview`, persist, and fan
// out `room:control` like any other playback change.
//

// Run `viewer:media:preferences`: store the sender's per-item choice and
// persist. Success answers nothing directly and fans out nothing: the
// choice is private to the viewer.
//

impl SocketState {
    /// Sender identity for per-`(room, user)` state. Post-gate sockets joined
    /// with an identity; an empty id fails the participant check as
    /// `invalid_payload` below.
    fn actor(&self) -> String {
        self.user_id.clone().unwrap_or_default()
    }
}

impl WsState {
    /// @channel /api/ws
    /// Broadcast your presence state to the room.
    /// Heartbeat carry: time, paused, loading — staleness dims the viewer entry.
    /// @tag presence
    /// @send ParticipantUpdate: $ParticipantUpdateMessage
    /// @openapi message ParticipantUpdate
    /// name: participant:update
    pub(crate) async fn handle_participant_update(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &ParticipantUpdateMessage,
    ) -> bool {
        let Some(room) = resolve_room(sock, msg.envelope.room_slug()) else {
            return nack(out_tx, "invalid_payload").await;
        };
        let actor = sock.actor();
        let now = now_ms();
        // The message already parsed once at the transport, so the struct
        // decode below only re-checks the already-typed shape; the room lookup
        // still runs first so `room_not_found` keeps its precedence over
        // `invalid_payload`.
        let broadcast = |room_state: &bakawatch_schema::room::RoomState| {
            self.fanout().publish(FanoutEvent::room(
                &room,
                presence_batch_event(&room, presence_entries(room_state)),
            ));
        };
        let updated = self
            .backend()
            .update_room(&room, |room_state| {
                apply_participant_update(room_state, &actor, msg, now)
                    .map_err(|_| PresenceError::InvalidPayload)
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
}

impl WsState {
    /// @channel /api/ws
    /// Broadcast a seek-bar probe while scrubbing.
    /// Live position preview; cleared on release, never moves playback.
    /// @tag presence
    /// @send SeekPreview: $SeekPreviewMessage
    /// @openapi message SeekPreview
    /// name: seek:preview
    pub(crate) async fn handle_seek_preview(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &SeekPreviewMessage,
    ) -> bool {
        let Some(room) = resolve_room(sock, msg.envelope.room_slug()) else {
            return nack(out_tx, "invalid_payload").await;
        };
        let actor = sock.actor();
        let now = now_ms();
        let updated = self
            .backend()
            .update_room(&room, |room_state| {
                apply_seek_preview(room_state, &actor, msg, now)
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

impl WsState {
    /// @channel /api/ws
    /// Advertise viewer media preferences.
    /// Quality and source choices the provider adapts to.
    /// @tag presence
    /// @send ViewerMediaPreferences: $ViewerMediaPreferencesMessage
    /// @openapi message ViewerMediaPreferences
    /// name: viewer:media:preferences
    pub(crate) async fn handle_viewer_preferences(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &ViewerMediaPreferencesMessage,
    ) -> bool {
        let Some(room) = resolve_room(sock, msg.envelope.room_slug()) else {
            return nack(out_tx, "invalid_payload").await;
        };
        let actor = sock.actor();
        let now = now_ms();
        let updated = self
            .backend()
            .update_room(&room, |room_state| {
                apply_viewer_preferences(room_state, &actor, msg, now)
                    .map_err(|_| PresenceError::InvalidPayload)
            })
            .await;
        match updated {
            Ok(_) => true,
            Err(RoomStateUpdateError::Mutate(_)) => nack(out_tx, "invalid_payload").await,
            Err(RoomStateUpdateError::NotFound) => nack(out_tx, "room_not_found").await,
            Err(_) => nack(out_tx, "internal").await,
        }
    }
}
