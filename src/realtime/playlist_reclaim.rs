//! Re-queue handler for abandoned resolve leases (N05, PLAN §4).
//!
//! [`spawn_reclaim_task`](crate::media::ytdlp::spawn_reclaim_task) finds
//! members of `media:ytdlp:pending-resolves` whose lease key is gone and hands
//! each `(room, item)` here. [`handle_abandoned_resolve`] loads the room
//! state: an item still `resolving` is re-run through the T19 resolver plus
//! the S05 proxy mint (exactly like [`playlist_live`](super::playlist_live)),
//! anything else is dropped without a re-run. A failed re-run marks the item error
//! with reason [`RESOLVE_ABANDONED`](crate::media::ytdlp::reclaim::RESOLVE_ABANDONED).
//! Every write goes through the room store and bumps the structural revision
//! via the [`playlist_cmd`](super::playlist_cmd) touch.
//! [`should_spawn_reclaim`] gates the spawn in `main.rs` to the live Valkey
//! backend; [`reclaim_task_interval`] ports `derivedResolveReclaimIntervalMs`
//! through [`reclaim_interval_ms`](crate::media::ytdlp::reclaim::reclaim_interval_ms).

use std::fmt::Display;
use std::future::Future;
use std::time::Duration;

use super::playlist_cmd::{PlaylistCtx, apply_resolve_error, apply_resolved};
use super::playlist_live::{allowlist, run_resolver};
use super::state::{RoomState, now_ms};
use super::store::RoomStoreError;
use crate::config::ServeConfig;
use crate::storage::valkey::Store;
use bakasync_domain::leases::{RESOLVE_ABANDONED, ReclaimDecision, reclaim_interval_ms};
use bakasync_domain::media::{ResolveFailure, ResolvedMedia};
use bakasync_domain::safety::SystemDns;

/// Spawn the reclaim interval only when the Valkey store is live. The fake
/// and disabled backends hold no leases, so there is nothing to reclaim.
#[must_use]
pub fn should_spawn_reclaim(has_live_store: bool) -> bool {
    has_live_store
}

/// Reclaim tick from `YTDLP_TIMEOUT_MS` (same port as N02).
#[must_use]
pub fn reclaim_task_interval(serve: &ServeConfig) -> Duration {
    Duration::from_millis(reclaim_interval_ms(serve.ytdlp_timeout_ms))
}

/// Room-state seam behind the re-queue handler: [`Store`] in production, an
/// in-memory map in tests.
pub trait ReclaimRoomStore {
    /// Load or save failure (logged; the pass counts it as marked error).
    type Error: Display;
    /// Load the room state, or `None` when the room is gone.
    fn load_room(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
    /// Persist the room state (atomic, no TTL).
    fn save_room(&self, state: &RoomState) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

impl ReclaimRoomStore for Store {
    type Error = RoomStoreError;

    async fn load_room(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        self.get_room_state(room_id).await
    }

    async fn save_room(&self, state: &RoomState) -> Result<(), RoomStoreError> {
        self.put_room_state(state).await
    }
}

/// Re-run one abandoned resolve: `resolve` maps `(url, name)` to the T19
/// outcome, minted before apply. A still-`resolving` item resolves-or-errors and
/// persists; anything else is dropped without a re-run or a write.
pub async fn handle_abandoned_resolve<S, F, Fut>(
    store: &S,
    serve: &ServeConfig,
    room_id: String,
    item_id: String,
    resolve: F,
) -> ReclaimDecision
where
    S: ReclaimRoomStore + Sync,
    F: FnOnce(String, Option<String>) -> Fut,
    Fut: Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send,
{
    let mut state = match store.load_room(&room_id).await {
        Ok(Some(state)) => state,
        Ok(None) => return ReclaimDecision::Dropped,
        Err(err) => {
            tracing::warn!(room = %room_id, item = %item_id, %err, "reclaim: room load failed");
            return ReclaimDecision::MarkedError;
        }
    };
    let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
        return ReclaimDecision::Dropped;
    };
    if item.ingest_status != "resolving" {
        return ReclaimDecision::Dropped;
    }
    let url = item.source_url.clone();
    let name = (!item.name.trim().is_empty()).then(|| item.name.clone());
    let outcome = resolve(url, name).await;
    let ctx = PlaylistCtx {
        actor_id: None,
        now_ms: now_ms(),
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    let decision = match outcome {
        Ok(media) => match apply_resolved(&mut state, &item_id, &media, &ctx) {
            Ok(()) => ReclaimDecision::Requeued,
            Err(_) => ReclaimDecision::MarkedError,
        },
        Err(_) => {
            let _ = apply_resolve_error(&mut state, &item_id, RESOLVE_ABANDONED, &ctx);
            ReclaimDecision::MarkedError
        }
    };
    if let Err(err) = store.save_room(&state).await {
        tracing::warn!(room = %room_id, item = %item_id, %err, "reclaim: room save failed");
        return ReclaimDecision::MarkedError;
    }
    decision
}

/// Live handler for `main.rs`: the T19 resolver plus the S05 proxy mint,
/// exactly as T12 runs it. Any failure — including an unavailable yt-dlp
/// binary — marks the item `resolve_abandoned`.
pub async fn handle_abandoned_resolve_live(
    store: &Store,
    serve: &ServeConfig,
    room_id: String,
    item_id: String,
) -> ReclaimDecision {
    let target = super::playlist_mint::MintTarget {
        room_id,
        item_id,
        allow: &allowlist(serve),
        now_ms: u64::try_from(now_ms()).unwrap_or(0),
    };
    super::playlist_mint::handle_abandoned_resolve_with_mint(
        store,
        store,
        &SystemDns,
        serve,
        target,
        |url: String, name: Option<String>| async move {
            run_resolver(serve, &allowlist(serve), &url, name.as_deref()).await
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::json;

    use super::*;
    use crate::realtime::{OwnerKind, PlaylistItem, create_room_state};
    use bakasync_domain::media::{PlaybackMode, SourceKind};

    #[derive(Default)]
    struct FakeRooms {
        rooms: Mutex<HashMap<String, RoomState>>,
    }

    impl ReclaimRoomStore for FakeRooms {
        type Error = String;

        async fn load_room(&self, room_id: &str) -> Result<Option<RoomState>, String> {
            Ok(self.rooms.lock().expect("rooms").get(room_id).cloned())
        }

        async fn save_room(&self, state: &RoomState) -> Result<(), String> {
            self.rooms
                .lock()
                .expect("rooms")
                .insert(state.room_id.clone(), state.clone());
            Ok(())
        }
    }

    fn serve_config() -> ServeConfig {
        use clap::Parser as _;
        crate::config::Cli::try_parse_from(["bakasync", "--valkey-url", "redis://127.0.0.1:6379"])
            .expect("serve config parses")
            .serve
    }

    fn serve_with_timeout(timeout_ms: u64) -> ServeConfig {
        use clap::Parser as _;
        crate::config::Cli::try_parse_from([
            "bakasync",
            "--valkey-url",
            "redis://127.0.0.1:6379",
            "--ytdlp-timeout-ms",
            &timeout_ms.to_string(),
        ])
        .expect("serve config parses")
        .serve
    }

    /// One room `r1` with one item `i1` in `status`; returns the store and
    /// the pre-handler structural revision.
    fn seeded_room(status: &str) -> (FakeRooms, u64) {
        let store = FakeRooms::default();
        let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
        state.playlist.push(PlaylistItem {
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
        store
            .rooms
            .lock()
            .expect("rooms")
            .insert("r1".to_owned(), state);
        (store, revision)
    }

    fn ready_media() -> ResolvedMedia {
        ResolvedMedia {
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
        }
    }

    fn saved_item(store: &FakeRooms) -> PlaylistItem {
        store
            .rooms
            .lock()
            .expect("rooms")
            .get("r1")
            .expect("room saved")
            .playlist
            .iter()
            .find(|item| item.id == "i1")
            .expect("item kept")
            .clone()
    }

    #[tokio::test]
    async fn resolving_item_is_rerun_and_marked_ready() {
        let (store, before) = seeded_room("resolving");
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
        let item = saved_item(&store);
        assert_eq!(item.ingest_status, "ready");
        assert_eq!(item.name, "Ready Title");
        assert_eq!(item.playable_url, "https://cdn.example/x.mp4");
        assert!(
            store.rooms.lock().expect("rooms")["r1"].structural_revision > before,
            "write must bump the revision"
        );
    }

    #[tokio::test]
    async fn ready_item_is_dropped_without_rerun() {
        let (store, before) = seeded_room("ready");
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
            store.rooms.lock().expect("rooms")["r1"].structural_revision,
            before,
            "drop writes nothing"
        );
    }

    #[tokio::test]
    async fn failing_rerun_marks_resolve_abandoned() {
        let (store, before) = seeded_room("resolving");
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
        let item = saved_item(&store);
        assert_eq!(item.ingest_status, "error");
        assert_eq!(
            item.extra.get("ingestError"),
            Some(&json!(RESOLVE_ABANDONED))
        );
        assert!(
            store.rooms.lock().expect("rooms")["r1"].structural_revision > before,
            "error write must bump the revision"
        );
    }

    #[tokio::test]
    async fn missing_room_or_item_is_dropped() {
        let serve = serve_config();
        let (store, before) = seeded_room("resolving");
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
            store.rooms.lock().expect("rooms")["r1"].structural_revision,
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
