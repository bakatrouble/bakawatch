//! Leftover participants: a row that never sent a heartbeat and has no live
//! socket on this instance is removed, so the viewers list stops showing it.
//!
//! Runs from the room ticker, which exists only while the room has sockets,
//! so the check per user is `has_user`. The write re-checks the heartbeat
//! inside the compare-and-set, so a heartbeat that lands meanwhile wins.

use std::convert::Infallible;

use super::RoomHub;
use crate::dispatch::presence_batch_event;
use crate::dispatch::s2c::presence_entries;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::presence::UNHEARTBEATED_GRACE_MS;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::shared::FanoutEvent;

impl RoomHub {
    /// Remove participants that never heartbeated, joined more than the grace
    /// ago, and hold no socket here; fan out `presence:batch` when one went.
    pub async fn prune_unheartbeated(&self, room: &str, cached: &RoomState) {
        let now = now_ms();
        let mut candidates = Vec::new();
        for uid in cached.unheartbeated_before(now - UNHEARTBEATED_GRACE_MS) {
            if !self.registry().has_user(room, &uid).await {
                candidates.push(uid);
            }
        }
        if candidates.is_empty() {
            return;
        }
        let outcome = self
            .backend()
            .update_room(room, |live| {
                let mut removed = false;
                for uid in &candidates {
                    let still_leftover = live
                        .participants
                        .get(uid)
                        .is_some_and(|p| p.presence.updated_at == 0);
                    if still_leftover {
                        removed |= live.remove_participant(uid, now).is_some();
                    }
                }
                Ok::<bool, Infallible>(removed)
            })
            .await;
        if let Ok((state, true)) = outcome {
            self.fanout().publish(FanoutEvent::room(
                room,
                presence_batch_event(room, presence_entries(&state)),
            ));
        }
    }
}
