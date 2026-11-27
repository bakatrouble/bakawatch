//! Leftover participants on live rooms: the ticker's share of the prune. A
//! row that never heartbeated, joined more than the grace ago, and holds no
//! socket on this instance is removed; the write is shared with the sweep
//! ([`crate::room::lifecycle::leftovers`]).

use super::RoomHub;
use crate::dispatch::presence_batch_event;
use crate::dispatch::s2c::presence_entries;
use crate::room::lifecycle::leftovers::prune_leftovers;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::presence::UNHEARTBEATED_GRACE_MS;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::shared::FanoutEvent;

impl RoomHub {
    /// Remove this room's leftover participants that hold no socket here, and
    /// fan out `presence:batch` when one went.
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
        if let Ok(Some(state)) =
            prune_leftovers(self.backend().store(), room, &candidates, now).await
        {
            self.fanout().publish(FanoutEvent::room(
                room,
                presence_batch_event(room, presence_entries(&state)),
            ));
        }
    }
}
