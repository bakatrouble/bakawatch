//! Per-room background ticker: `presence:batch` + `room:control` (T09).
//!
//! Started lazily by the first join in a room, stopped when the room goes
//! quiet. The 250 ms interval drives emissions only — no Valkey reads: the
//! per-room [`RoomCache`](super::RoomCache) (fed by pub/sub) serves the
//! state, so idle rooms cost nothing. Presence uses the fake-able
//! [`should_emit_presence_batch`] cadence; `room:control` fires when the
//! cached `structural_revision` moves past the baseline taken at start.

use std::convert::Infallible;
use std::time::Duration;

use super::RoomHub;
use crate::dispatch::{control_changed, presence_batch_event, should_emit_presence_batch};
use crate::dispatch::{control_event, s2c::presence_entries};
use crate::room::playback::sponsor::{evaluate_skip, sponsor_pending};
use crate::room::playback::wait::{evaluate_wait, wait_pending};
use crate::room::state::now_ms;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;

/// Advance the buffering wait on the cached state. The change is computed on a
/// copy first, so a tick with nothing to do never writes; a real change is
/// persisted through the compare-and-set update.
async fn tick_buffering_wait(state: &RoomHub, room: &str, cached: &RoomState) {
    let limit = state.serve_config().room_action_log_limit;
    let mut probe = cached.clone();
    if !evaluate_wait(&mut probe, now_ms(), limit) {
        return;
    }
    let saved = state
        .backend()
        .update_room(room, |live| {
            Ok::<bool, Infallible>(evaluate_wait(live, now_ms(), limit))
        })
        .await;
    if saved.is_err() {
        tracing::debug!("buffering wait tick not saved");
    }
}

/// Advance the SponsorBlock skip on the cached state: the server seeks the room
/// past a skip segment once its grace has run. Same copy-then-write shape as
/// the buffering wait.
async fn tick_sponsor(state: &RoomHub, room: &str, cached: &RoomState) {
    let limit = state.serve_config().room_action_log_limit;
    let mut probe = cached.clone();
    if !evaluate_skip(&mut probe, now_ms(), limit) {
        return;
    }
    let saved = state
        .backend()
        .update_room(room, |live| {
            Ok::<bool, Infallible>(evaluate_skip(live, now_ms(), limit))
        })
        .await;
    if saved.is_err() {
        tracing::debug!("sponsor skip tick not saved");
    }
}

/// Start the ticker for `room` unless one is already running.
pub fn ensure_started(room_id: &str, state: RoomHub) {
    if !state.registry().claim_ticker(room_id) {
        return;
    }
    let room = room_id.to_owned();
    tokio::spawn(async move {
        state.room_cache().ensure_subscriber(&room, &state);
        let mut ticker = tokio::time::interval(Duration::from_millis(250));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_emit: Option<i64> = None;
        let mut baselined = false;
        let mut last_revision: Option<u64> = None;
        loop {
            ticker.tick().await;
            if state.is_draining() {
                break;
            }
            if state.registry().is_empty(&room).await {
                break;
            }
            let Some(cached) = state.room_cache().get(&room).await else {
                continue;
            };
            if !baselined {
                // Suppress the initial `room:control`: the baseline is the
                // first cached state, like the earlier priming GET.
                last_revision = Some(cached.structural_revision);
                baselined = true;
            }
            if wait_pending(&cached) {
                tick_buffering_wait(&state, &room, &cached).await;
            }
            if sponsor_pending(&cached) {
                tick_sponsor(&state, &room, &cached).await;
            }
            let now = now_ms();
            if should_emit_presence_batch(now, last_emit) {
                last_emit = Some(now);
                state.fanout().publish(FanoutEvent::room(
                    &room,
                    presence_batch_event(&room, presence_entries(&cached)),
                ));
            }
            if last_revision.is_none_or(|rev| control_changed(rev, cached.structural_revision)) {
                last_revision = Some(cached.structural_revision);
                state
                    .fanout()
                    .publish(FanoutEvent::room(&room, control_event(&cached)));
            }
        }
        state.room_cache().evict(&room).await;
        state.registry().release_ticker(&room);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakawatch_schema::room::OwnerKind;
    use bakawatch_schema::room::create_room_state;

    fn sample(room: &str, revision: u64, structural: u64) -> bakawatch_schema::room::RoomState {
        let mut state = create_room_state(room, "u1", OwnerKind::User, 1_700_000_000_000);
        state.revision = revision;
        state.structural_revision = structural;
        state
    }

    /// Live store holding `room` at revision 5 with one member joined so the
    /// ticker stays alive.
    async fn started_state(room: &str) -> (RoomHub, crate::hub::rooms::SocketId) {
        let state = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
        state
            .backend()
            .store()
            .live
            .put_state(&sample(room, 5, 3))
            .await
            .expect("seed");
        let sock = state.registry().alloc_socket();
        state.registry().join(room, sock, None).await;
        (state, sock)
    }

    /// Next event of `type` within the timeout.
    async fn next_of(
        rx: &mut tokio::sync::broadcast::Receiver<FanoutEvent>,
        want: &str,
        timeout_each_ms: u64,
        tries: usize,
    ) -> Option<serde_json::Value> {
        for _ in 0..tries {
            match tokio::time::timeout(Duration::from_millis(timeout_each_ms), rx.recv()).await {
                Ok(Ok(ev)) if ev.value["type"] == want => return Some(ev.value),
                _ => {}
            }
        }
        None
    }

    #[tokio::test]
    async fn presence_batches_come_from_cache() {
        let room = "ticker-cache-1";
        let (state, _sock) = started_state(room).await;
        let mut rx = state.subscribe();
        ensure_started(room, state.clone());
        let first = next_of(&mut rx, "presence:batch", 500, 10).await;
        assert!(first.is_some(), "presence batch fires from cache");
        let second = next_of(&mut rx, "presence:batch", 500, 10).await;
        assert!(second.is_some(), "presence batches repeat on cadence");
        // A write publishes; the cache updates from the pub/sub feed.
        let live = state.backend().store().live.clone();
        let next = live.get_state(room).await.expect("read").expect("room");
        live.put_state(&next).await.expect("write");
        let expected = live
            .get_state(room)
            .await
            .expect("read")
            .expect("room")
            .revision;
        for _ in 0..50 {
            if state
                .room_cache()
                .get(room)
                .await
                .is_some_and(|s| s.revision == expected)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            state.room_cache().get(room).await.expect("cached").revision,
            expected
        );
        state.drain();
    }

    #[tokio::test]
    async fn control_fires_on_structural_change() {
        let room = "ticker-cache-2";
        let (state, _sock) = started_state(room).await;
        let mut rx = state.subscribe();
        ensure_started(room, state.clone());
        assert!(next_of(&mut rx, "presence:batch", 500, 10).await.is_some());
        // Wait for the cache subscriber to hold the room before publishing,
        // so the write below is seen by the running ticker.
        for _ in 0..100 {
            if state.room_cache().get(room).await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(state.room_cache().get(room).await.is_some(), "cache warm");
        // Structural bump through the store.
        let live = state.backend().store().live.clone();
        let mut next = live.get_state(room).await.expect("read").expect("room");
        next.revision = next.revision.saturating_add(1);
        next.structural_revision = 4;
        live.put_state(&next).await.expect("write");
        let control = next_of(&mut rx, "room:control", 500, 10).await;
        assert_eq!(
            control.expect("control event")["payload"]["state"]["structuralRevision"],
            4
        );
        state.drain();
    }

    #[tokio::test]
    async fn quiet_room_releases_subscription() {
        let room = "ticker-cache-3";
        let (state, sock) = started_state(room).await;
        ensure_started(room, state.clone());
        for _ in 0..50 {
            if state.room_cache().get(room).await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(state.room_cache().get(room).await.is_some());
        assert_eq!(state.room_cache().sub_count(), 1);
        state.registry().leave_all(sock).await;
        for _ in 0..50 {
            if state.room_cache().get(room).await.is_none() && state.room_cache().sub_count() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            state.room_cache().get(room).await.is_none(),
            "cache evicted"
        );
        assert_eq!(state.room_cache().sub_count(), 0, "subscription released");
        assert!(state.registry().claim_ticker(room), "ticker released");
    }
}
