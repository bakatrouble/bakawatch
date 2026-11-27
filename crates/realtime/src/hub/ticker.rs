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

use crate::room::lifecycle::leftovers::prune_leftovers;
use bakawatch_schema::room::rules::presence::UNHEARTBEATED_GRACE_MS;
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
            // Heal a dead subscriber on every tick: a frozen cache would
            // otherwise keep serving old presence until the room empties.
            state.room_cache().ensure_subscriber(&room, &state);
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
            if cached.wait_pending() {
                state.tick_buffering_wait(&room, &cached).await;
            }
            if cached.sponsor_pending() {
                state.tick_sponsor(&room, &cached).await;
            }
            state.prune_unheartbeated(&room, &cached).await;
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
    /// Remove this room's leftover participants that hold no socket here
    /// (never heartbeated, joined past the grace), and fan out
    /// `presence:batch` when one went. The write is shared with the sweep.
    async fn prune_unheartbeated(&self, room: &str, cached: &RoomState) {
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

    /// Advance the buffering wait on the cached state. The change is computed on a
    /// copy first, so a tick with nothing to do never writes; a real change is
    /// persisted through the compare-and-set update.
    async fn tick_buffering_wait(&self, room: &str, cached: &RoomState) {
        let limit = self.serve_config().room_action_log_limit;
        let mut probe = cached.clone();
        if !probe.evaluate_wait(now_ms(), limit) {
            return;
        }
        let saved = self
            .backend()
            .update_room(room, |live| {
                Ok::<bool, Infallible>(live.evaluate_wait(now_ms(), limit))
            })
            .await;
        if saved.is_err() {
            tracing::debug!("buffering wait tick not saved");
        }
    }

    /// Advance the SponsorBlock skip on the cached state: the server seeks the room
    /// past a skip segment once its grace has run. Same copy-then-write shape as
    /// the buffering wait.
    async fn tick_sponsor(&self, room: &str, cached: &RoomState) {
        let limit = self.serve_config().room_action_log_limit;
        let mut probe = cached.clone();
        if !probe.evaluate_skip(now_ms(), limit) {
            return;
        }
        let saved = self
            .backend()
            .update_room(room, |live| {
                Ok::<bool, Infallible>(live.evaluate_skip(now_ms(), limit))
            })
            .await;
        if saved.is_err() {
            tracing::debug!("sponsor skip tick not saved");
        }
    }
}
