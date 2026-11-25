//! Re-queue handler for abandoned resolve leases.
//!
//! [`spawn_reclaim_task`](bakawatch_media::ytdlp::spawn_reclaim_task) finds
//! members of `media:ytdlp:pending-resolves` whose lease key is gone and hands
//! each `(room, item)` here. [`handle_abandoned_resolve`] loads the room
//! state: an item still `resolving` is re-run through the T19 resolver plus
//! the S05 proxy mint (exactly like [`playlist_live`](crate::resolve::live)),
//! anything else is dropped without a re-run. A failed re-run marks the item error
//! with reason [`RESOLVE_ABANDONED`](bakawatch_media::ytdlp::reclaim::RESOLVE_ABANDONED).
//! Every write goes through the room store and bumps the structural revision
//! via the [`playlist_cmd`](crate::playlist::cmd) touch.
//! [`should_spawn_reclaim`] gates the spawn in `main.rs` to the live Valkey
//! backend; [`reclaim_task_interval`] ports `derivedResolveReclaimIntervalMs`
//! through [`reclaim_interval_ms`](bakawatch_media::ytdlp::reclaim::reclaim_interval_ms).

use std::future::Future;
use std::time::Duration;

use crate::config::WsConfig;
use crate::playlist::cmd::{PlaylistCtx, apply_resolve_error, apply_resolved};
use crate::resolve::live::{allowlist, run_resolver};
use crate::room::state::now_ms;
use bakawatch_egress::dns::SystemDns;
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_schema::room::RoomState;
use bakawatch_store::Store;
use bakawatch_store::leases::{RESOLVE_ABANDONED, ReclaimDecision, reclaim_interval_ms};

/// Spawn the reclaim interval only when the Valkey store is live. The fake
/// and disabled backends hold no leases, so there is nothing to reclaim.
#[must_use]
pub fn should_spawn_reclaim(has_live_store: bool) -> bool {
    has_live_store
}

/// Reclaim tick from `YTDLP_TIMEOUT_MS` (same port as N02).
#[must_use]
pub fn reclaim_task_interval(serve: &WsConfig) -> Duration {
    Duration::from_millis(reclaim_interval_ms(serve.ytdlp_timeout_ms))
}

/// The still-`resolving` item selected for a re-run, with its room state.
struct PendingResolve {
    state: RoomState,
    url: String,
    name: Option<String>,
}

/// Load the room and pick `item_id` when still `resolving`; `Ok(None)` is a
/// drop, `Err(())` a failed load (mark the item error).
async fn load_pending_resolve(
    store: &Store,
    room_id: &str,
    item_id: &str,
) -> Result<Option<PendingResolve>, ()> {
    let state = match store.live.get_state(room_id).await {
        Ok(Some(state)) => state,
        Ok(None) => return Ok(None),
        Err(err) => {
            tracing::warn!(room = %room_id, item = %item_id, %err, "reclaim: room load failed");
            return Err(());
        }
    };
    let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
        return Ok(None);
    };
    if item.ingest_status != "resolving" {
        return Ok(None);
    }
    Ok(Some(PendingResolve {
        url: item.source_url.clone(),
        name: (!item.name.trim().is_empty()).then(|| item.name.clone()),
        state,
    }))
}

/// Re-run one abandoned resolve: `resolve` maps `(url, name)` to the T19
/// outcome, minted before apply. A still-`resolving` item resolves-or-errors and
/// persists; anything else is dropped without a re-run or a write.
pub async fn handle_abandoned_resolve<F, Fut>(
    store: &Store,
    serve: &WsConfig,
    room_id: String,
    item_id: String,
    resolve: F,
) -> ReclaimDecision
where
    F: FnOnce(String, Option<String>) -> Fut,
    Fut: Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send,
{
    let pending = match load_pending_resolve(store, &room_id, &item_id).await {
        Ok(Some(pending)) => pending,
        Ok(None) => return ReclaimDecision::Dropped,
        Err(()) => return ReclaimDecision::MarkedError,
    };
    let mut state = pending.state;
    let outcome = resolve(pending.url, pending.name).await;
    let ctx = PlaylistCtx {
        actor_id: None,
        now_ms: now_ms(),
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    let decision = if let Ok(media) = outcome {
        apply_resolved(&mut state, &item_id, &media, &ctx)
            .map_or(ReclaimDecision::MarkedError, |()| ReclaimDecision::Requeued)
    } else {
        let _ = apply_resolve_error(&mut state, &item_id, RESOLVE_ABANDONED, &ctx);
        ReclaimDecision::MarkedError
    };
    if let Err(err) = store.live.put_state(&state).await {
        tracing::warn!(room = %room_id, item = %item_id, %err, "reclaim: room save failed");
        return ReclaimDecision::MarkedError;
    }
    decision
}

/// Live handler for `main.rs`: the T19 resolver plus the S05 proxy mint,
/// exactly as T12 runs it. Any failure — including an unavailable yt-dlp
/// binary — marks the item `resolve_abandoned`.
pub async fn handle_abandoned_resolve_live(
    store: &bakawatch_store::Store,
    serve: &WsConfig,
    room_id: String,
    item_id: String,
) -> ReclaimDecision {
    let target = crate::resolve::mint::MintTarget {
        room_id,
        item_id,
        allow: &allowlist(serve),
        now_ms: u64::try_from(now_ms()).unwrap_or(0),
    };
    Box::pin(crate::resolve::mint::handle_abandoned_resolve_with_mint(
        store,
        &SystemDns,
        serve,
        target,
        |url: String, name: Option<String>| async move {
            Box::pin(run_resolver(
                serve,
                &allowlist(serve),
                &url,
                name.as_deref(),
            ))
            .await
        },
    ))
    .await
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::json;

    use super::*;
    use bakawatch_media::model::SourceKind;
    use bakawatch_schema::room::create_room_state;
    use bakawatch_schema::room::{OwnerKind, PlaylistItem};
    use bakawatch_schema::shared::PlaybackMode;

    fn serve_config() -> WsConfig {
        WsConfig::test_config()
    }

    fn serve_with_timeout(timeout_ms: u64) -> WsConfig {
        let mut config = WsConfig::test_config();
        config.ytdlp_timeout_ms = timeout_ms;
        config.ytdlp.timeout = std::time::Duration::from_millis(timeout_ms);
        config.ytdlp.timeout_ms = timeout_ms;
        config
    }

    async fn live_rooms() -> bakawatch_store::Store {
        bakawatch_store::test_helpers::live_store().await
    }

    async fn seeded_room(status: &str) -> (bakawatch_store::Store, u64) {
        let store = live_rooms().await;
        let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
        state.playlist.push(PlaylistItem {
            sponsor_segments: Vec::new(),
            chapters: Vec::new(),
            id: "i1".to_owned(),
            name: "seed".to_owned(),
            source_kind: "remote_url".to_owned(),
            playback_mode: String::new(),
            source_url: "https://cdn.example/x.mp4".to_owned(),
            playable_url: String::new(),
            ingest_status: status.to_owned(),
            extra: HashMap::new(),
        });
        let revision = state.structural_revision;
        store.live.put_state(&state).await.expect("seed");
        (store, revision)
    }

    fn ready_media() -> ResolvedMedia {
        ResolvedMedia {
            sponsor_segments: Vec::new(),
            chapters: Vec::new(),
            source_url: "https://cdn.example/x.mp4".to_owned(),
            playable_url: "https://cdn.example/x.mp4".to_owned(),
            title: "Ready Title".to_owned(),
            duration_secs: Some(120),
            author: None,
            playback_mode: PlaybackMode::Direct,
            source_kind: SourceKind::Direct,
            streams: Vec::new(),
            default_stream_id: None,
            text_tracks: Vec::new(),
            audio_tracks: Vec::new(),
            is_live: false,
            paired_hls: None,
            thumbnail_url: None,
            unavailable_text_tracks: Vec::new(),
        }
    }

    async fn saved_item(store: &bakawatch_store::Store) -> PlaylistItem {
        store
            .live
            .get_state("r1")
            .await
            .expect("read")
            .expect("room saved")
            .playlist
            .iter()
            .find(|item| item.id == "i1")
            .expect("item kept")
            .clone()
    }

    #[tokio::test]
    async fn resolving_item_is_rerun_and_marked_ready() {
        let (store, before) = seeded_room("resolving").await;
        let serve = serve_config();
        let called = Arc::new(AtomicBool::new(false));
        let hit = called.clone();
        let decision = handle_abandoned_resolve(
            &store,
            &serve,
            "r1".to_owned(),
            "i1".to_owned(),
            |url: String, _name: Option<String>| {
                hit.store(true, Ordering::SeqCst);
                assert_eq!(url, "https://cdn.example/x.mp4");
                async move { Ok::<ResolvedMedia, ResolveFailure>(ready_media()) }
            },
        )
        .await;
        assert_eq!(decision, ReclaimDecision::Requeued);
        assert!(called.load(Ordering::SeqCst), "resolver must re-run");
        let item = saved_item(&store).await;
        assert_eq!(item.ingest_status, "ready");
        assert_eq!(item.name, "Ready Title");
        assert_eq!(item.playable_url, "https://cdn.example/x.mp4");
        assert!(
            store
                .live
                .get_state("r1")
                .await
                .expect("read")
                .expect("room")
                .structural_revision
                > before,
            "write must bump the revision"
        );
    }

    #[tokio::test]
    async fn ready_item_is_dropped_without_rerun() {
        let (store, before) = seeded_room("ready").await;
        let serve = serve_config();
        let called = Arc::new(AtomicBool::new(false));
        let hit = called.clone();
        let decision = handle_abandoned_resolve(
            &store,
            &serve,
            "r1".to_owned(),
            "i1".to_owned(),
            |_url: String, _name: Option<String>| {
                hit.store(true, Ordering::SeqCst);
                async move { Ok::<ResolvedMedia, ResolveFailure>(ready_media()) }
            },
        )
        .await;
        assert_eq!(decision, ReclaimDecision::Dropped);
        assert!(!called.load(Ordering::SeqCst), "no re-run for a ready item");
        assert_eq!(
            store
                .live
                .get_state("r1")
                .await
                .expect("read")
                .expect("room")
                .structural_revision,
            before,
            "drop writes nothing"
        );
    }

    #[tokio::test]
    async fn failing_rerun_marks_resolve_abandoned() {
        let (store, before) = seeded_room("resolving").await;
        let serve = serve_config();
        let decision = handle_abandoned_resolve(
            &store,
            &serve,
            "r1".to_owned(),
            "i1".to_owned(),
            |_url: String, _name: Option<String>| async move {
                Err::<ResolvedMedia, ResolveFailure>(ResolveFailure::MetadataFailed(
                    "boom".to_owned(),
                ))
            },
        )
        .await;
        assert_eq!(decision, ReclaimDecision::MarkedError);
        let item = saved_item(&store).await;
        assert_eq!(item.ingest_status, "error");
        assert_eq!(
            item.extra.get("ingestError"),
            Some(&json!(RESOLVE_ABANDONED))
        );
        assert!(
            store
                .live
                .get_state("r1")
                .await
                .expect("read")
                .expect("room")
                .structural_revision
                > before,
            "error write must bump the revision"
        );
    }

    #[tokio::test]
    async fn missing_room_or_item_is_dropped() {
        let serve = serve_config();
        let (store, before) = seeded_room("resolving").await;
        for (room, item) in [("nope", "i1"), ("r1", "nope")] {
            let decision = handle_abandoned_resolve(
                &store,
                &serve,
                room.to_owned(),
                item.to_owned(),
                |_url: String, _name: Option<String>| async move {
                    Ok::<ResolvedMedia, ResolveFailure>(ready_media())
                },
            )
            .await;
            assert_eq!(
                decision,
                ReclaimDecision::Dropped,
                "room={room} item={item}"
            );
        }
        assert_eq!(
            store
                .live
                .get_state("r1")
                .await
                .expect("read")
                .expect("room")
                .structural_revision,
            before,
            "drops write nothing"
        );
    }

    #[test]
    fn reclaim_task_interval_matches_derived_formula() {
        // Port of `derivedResolveReclaimIntervalMs`: max(5 s, ttl * 500 ms).
        for (timeout_ms, expected_ms) in [(30_000, 10_000), (10_000, 5_000), (1_000, 5_000)] {
            assert_eq!(
                reclaim_task_interval(&serve_with_timeout(timeout_ms)),
                Duration::from_millis(expected_ms),
                "timeout_ms={timeout_ms}"
            );
        }
    }

    #[test]
    fn spawn_decision_follows_store_liveness() {
        assert!(should_spawn_reclaim(true), "live Valkey spawns the task");
        assert!(
            !should_spawn_reclaim(false),
            "fake/disabled backend skips it"
        );
    }
}
