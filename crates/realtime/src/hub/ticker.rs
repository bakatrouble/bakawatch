//! Per-room background ticker: `presence:batch` + `room:control`.
//!
//! Started lazily by the first join in a room, stopped when the room goes
//! quiet. The 250 ms interval drives emissions only — no Valkey reads: the
//! per-room [`RoomCache`](super::RoomCache) (fed by pub/sub) serves the
//! state, so idle rooms cost nothing. Presence uses the fake-able
//! [`should_emit_presence_batch`] cadence; `room:control` fires when the
//! cached playlist or playback generation differs from the last one announced
//! (the baseline is the first cached state). The generation covers the
//! playback changes the ticker makes itself (buffering wait, SponsorBlock).
//! Presence moves the live revision on every update, so it does not drive this
//! frame.

use std::convert::Infallible;
use std::time::Duration;

use super::RoomHub;
use super::rooms::TickerClaim;
use crate::dispatch::{control_event, s2c::presence_entries};
use crate::dispatch::{presence_batch_event, should_emit_presence_batch};
use bakawatch_schema::room::rules::playback::sponsor::{evaluate_skip, sponsor_pending};
use bakawatch_schema::room::rules::playback::wait::{evaluate_wait, wait_pending};
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::room::{PlaylistItem, RoomState};
use bakawatch_schema::shared::FanoutEvent;

/// Start the ticker for `room` unless one is already running. The claim is
/// released by [`TickerClaim`] on every exit of the task, panics included.
pub fn ensure_started(room_id: &str, state: RoomHub) {
    if !state.registry().claim_ticker(room_id) {
        return;
    }
    let room = room_id.to_owned();
    let mut claim = TickerClaim::new(state.registry().clone(), &room);
    tokio::spawn(async move {
        state.room_cache().ensure_subscriber(&room, &state);
        let mut ticker = tokio::time::interval(Duration::from_millis(250));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_emit: Option<i64> = None;
        let mut baselined = false;
        let mut last_playlist: Option<Vec<PlaylistItem>> = None;
        let mut last_generation: Option<u64> = None;
        loop {
            ticker.tick().await;
            if state.is_draining() {
                break;
            }
            if state.registry().is_empty(&room).await {
                // Evict first, then give up the claim only if the room is
                // still empty. A join that raced in keeps this ticker, and
                // its cache feed is restarted.
                state.room_cache().evict(&room).await;
                if state.registry().release_ticker_if_empty(&room).await {
                    claim.disarm();
                    return;
                }
                state.room_cache().ensure_subscriber(&room, &state);
                continue;
            }
            let Some(cached) = state.room_cache().get(&room).await else {
                continue;
            };
            if !baselined {
                // Suppress the initial `room:control`: the baseline is the
                // first cached playlist, like the earlier priming GET.
                last_playlist = Some(cached.playlist.clone());
                last_generation = Some(cached.generation);
                baselined = true;
            }
            if wait_pending(&cached) {
                state.tick_buffering_wait(&room, &cached).await;
            }
            if sponsor_pending(&cached) {
                state.tick_sponsor(&room, &cached).await;
            }
            let now = now_ms();
            if should_emit_presence_batch(now, last_emit) {
                last_emit = Some(now);
                state.fanout().publish(FanoutEvent::room(
                    &room,
                    presence_batch_event(&room, presence_entries(&cached)),
                ));
            }
            if last_playlist.as_ref() != Some(&cached.playlist)
                || last_generation != Some(cached.generation)
            {
                last_playlist = Some(cached.playlist.clone());
                last_generation = Some(cached.generation);
                state
                    .fanout()
                    .publish(FanoutEvent::room(&room, control_event(&cached)));
            }
        }
        // Draining: the claim drops here and is released.
        state.room_cache().evict(&room).await;
    });
}

impl RoomHub {
    /// Advance the buffering wait on the cached state. The change is computed on a
    /// copy first, so a tick with nothing to do never writes; a real change is
    /// persisted through the compare-and-set update.
    async fn tick_buffering_wait(&self, room: &str, cached: &RoomState) {
        let limit = self.serve_config().room_action_log_limit;
        let mut probe = cached.clone();
        if !evaluate_wait(&mut probe, now_ms(), limit) {
            return;
        }
        let saved = self
            .backend()
            .update_room(room, |live| {
                Ok::<bool, Infallible>(evaluate_wait(live, now_ms(), limit))
            })
            .await;
        if saved.is_err() {
            tracing::debug!("buffering wait tick not saved");
        }
    }
}

impl RoomHub {
    /// Advance the SponsorBlock skip on the cached state: the server seeks the room
    /// past a skip segment once its grace has run. Same copy-then-write shape as
    /// the buffering wait.
    async fn tick_sponsor(&self, room: &str, cached: &RoomState) {
        let limit = self.serve_config().room_action_log_limit;
        let mut probe = cached.clone();
        if !evaluate_skip(&mut probe, now_ms(), limit) {
            return;
        }
        let saved = self
            .backend()
            .update_room(room, |live| {
                Ok::<bool, Infallible>(evaluate_skip(live, now_ms(), limit))
            })
            .await;
        if saved.is_err() {
            tracing::debug!("sponsor skip tick not saved");
        }
    }
}
