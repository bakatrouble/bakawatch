//! Per-room background ticker: `presence:batch` + `room:control` (T09).
//!
//! Started lazily by the first join in a room, stopped when the room goes
//! quiet. One `tokio::time::interval` (250 ms, `PLAN.md` §2.3) drives both
//! emissions — never a sleep loop:
//!
//! * `presence:batch` only when [`should_emit_presence_batch`] says the
//!   cadence elapsed (fake-able clock, tested in `dispatch`);
//! * `room:control` only when `structural_revision` moved ([`control_changed`]).
//!
//! Both go through the shared [`Fanout`](super::Fanout) with the room id
//! attached, so only member sockets forward them.

use std::time::Duration;

use super::{FanoutEvent, WsState};
use crate::realtime::dispatch::{
    control_changed, presence_batch_event, should_emit_presence_batch,
};
use crate::realtime::dispatch::{control_event, s2c::presence_entries};
use crate::realtime::state::now_ms;

/// Start the ticker for `room` unless one is already running.
pub fn ensure_started(room_id: &str, state: WsState) {
    if !state.registry().claim_ticker(room_id) {
        return;
    }
    let room = room_id.to_owned();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(250));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_emit: Option<i64> = None;
        let mut last_revision: Option<u64> = state
            .backend()
            .load(&room)
            .await
            .map(|s| s.structural_revision);
        loop {
            ticker.tick().await;
            if state.registry().is_empty(&room).await {
                break;
            }
            let Some(live) = state.backend().load(&room).await else {
                continue;
            };
            let now = now_ms();
            if should_emit_presence_batch(now, last_emit) {
                last_emit = Some(now);
                state.fanout().publish(FanoutEvent::room(
                    &room,
                    presence_batch_event(&room, presence_entries(&live)),
                ));
            }
            if last_revision.is_none_or(|rev| control_changed(rev, live.structural_revision)) {
                last_revision = Some(live.structural_revision);
                state
                    .fanout()
                    .publish(FanoutEvent::room(&room, control_event(&live)));
            }
        }
        state.registry().release_ticker(&room);
    });
}
