//! Participant departure: when a user's last socket leaves a room, their
//! participant row goes and the room gets a `presence:batch` at once.
//!
//! The durable role stays in the SQL half, so a rejoin restores it; only
//! the ephemeral participant entry (presence, clocks, name) is dropped.

use std::convert::Infallible;

use super::RoomHub;
use super::rooms::Departure;
use crate::dispatch::presence_batch_event;
use crate::dispatch::s2c::presence_entries;
use crate::room::lifecycle::prune::schedule_owner_prune;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::state::{now_ms, remove_participant};
use bakawatch_schema::shared::FanoutEvent;

impl RoomHub {
    /// Remove each departed user's participant row and fan out the room's
    /// `presence:batch` without waiting for the ticker cadence. Rooms that
    /// are gone, or that no longer hold the row, are skipped. When the
    /// owner is the one who left, the room is queued for owner succession.
    pub async fn note_participants_left(&self, departed: &[Departure]) {
        let now = now_ms();
        for (room, user) in departed {
            // The list is a snapshot from the disconnect: a fast rejoin can
            // register a new socket after it was built. Keep the row for a
            // user who is back, or the rejoin loses presence until it joins
            // again.
            if self.registry().has_user(room, user).await {
                continue;
            }
            let Some(state) = self.remove_departed(room, user, now).await else {
                continue;
            };
            if state.owner_id == *user {
                let queued = schedule_owner_prune(
                    self.backend.store(),
                    room,
                    &state.owner_id,
                    state.owner_kind,
                    now,
                )
                .await;
                if let Err(err) = queued {
                    tracing::warn!(room = %bakawatch_telemetry::redact::redact("roomId", room), "owner prune queue failed: {err:?}");
                }
            }
            self.fanout().publish(FanoutEvent::room(
                room,
                presence_batch_event(room, presence_entries(&state)),
            ));
        }
    }

    /// Drop one departed user's participant row; `Some(state)` when a row went.
    async fn remove_departed(&self, room: &str, user: &str, now: i64) -> Option<RoomState> {
        let outcome = self
            .backend
            .update_room(room, |state| {
                Ok::<bool, Infallible>(remove_participant(state, user, now).is_some())
            })
            .await;
        match outcome {
            Ok((state, true)) => Some(state),
            _ => None,
        }
    }
}
