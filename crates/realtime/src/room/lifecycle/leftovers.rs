//! Leftover participants: rows that never sent a heartbeat and have no live
//! socket. Two callers use this one write: the room ticker (live rooms, per
//! user socket check) and the temporary-room sweep (rooms with no sockets at
//! all). The rule itself lives in the schema
//! ([`RoomState::unheartbeated_before`]); this module only does the guarded
//! write.

use std::convert::Infallible;

use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_schema::room::RoomState;
use bakawatch_store::Store;

/// Remove the listed participants whose heartbeat is still missing, in one
/// compare-and-set write. The heartbeat is re-checked inside the write, so a
/// heartbeat that landed after the candidates were read keeps its row.
/// `Ok(Some(state))` when a row went, `Ok(None)` when none did.
///
/// # Errors
/// The [`RoomStateUpdateError`] of the underlying room write.
pub async fn prune_leftovers(
    store: &Store,
    room_id: &str,
    candidates: &[String],
    now_ms: i64,
) -> Result<Option<RoomState>, RoomStateUpdateError<Infallible>> {
    let (state, removed) = room_state_update(store, room_id, |live| {
        let mut removed = false;
        for uid in candidates {
            let still_leftover = live
                .participants
                .get(uid)
                .is_some_and(|p| p.presence.updated_at == 0);
            if still_leftover {
                removed |= live.remove_participant(uid, now_ms).is_some();
            }
        }
        Ok::<bool, Infallible>(removed)
    })
    .await?;
    Ok(removed.then_some(state))
}
