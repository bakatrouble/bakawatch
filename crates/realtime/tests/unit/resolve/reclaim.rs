use bakawatch_schema::instant::from_unix_millis;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bakawatch_media::model::ResolveFailure;
use bakawatch_media::model::ResolvedMedia;
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::resolve::reclaim::*;
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem};
use bakawatch_schema::shared::PlaybackMode;
use bakawatch_store::leases::RESOLVE_ABANDONED;
use bakawatch_store::leases::ReclaimDecision;
use std::time::Duration;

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
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: String::new(),
        source_url: "https://cdn.example/x.mp4".to_owned(),
        playable_url: String::new(),
        ingest_status: status.to_owned(),
        ..Default::default()
    });
    store.live.put_state(&state).await.expect("seed");
    let revision = store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room")
        .revision;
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
    let revision_before = store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room")
        .revision;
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
    let saved_state = store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room");
    assert_eq!(
        saved_state.revision,
        before + 1,
        "a resolver write moves the live revision once"
    );
    assert!(
        store
            .live
            .get_state("r1")
            .await
            .expect("read")
            .expect("room")
            .revision
            > revision_before,
        "write must bump the record revision"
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
            .revision,
        before,
        "drop writes nothing"
    );
}

#[tokio::test]
async fn failing_rerun_marks_resolve_abandoned() {
    let (store, before) = seeded_room("resolving").await;
    let serve = serve_config();
    let revision_before = store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room")
        .revision;
    let decision = handle_abandoned_resolve(
        &store,
        &serve,
        "r1".to_owned(),
        "i1".to_owned(),
        |_url: String, _name: Option<String>| async move {
            Err::<ResolvedMedia, ResolveFailure>(ResolveFailure::MetadataFailed("boom".to_owned()))
        },
    )
    .await;
    assert_eq!(decision, ReclaimDecision::MarkedError);
    let item = saved_item(&store).await;
    assert_eq!(item.ingest_status, "error");
    assert_eq!(item.ingest_error.as_deref(), Some(RESOLVE_ABANDONED));
    let after = store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room");
    assert_eq!(
        after.revision,
        before + 1,
        "a resolver error moves the live revision once"
    );
    assert!(
        after.revision > revision_before,
        "error write must bump the record revision"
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
            .revision,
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

/// SYNC-285: a WS write that lands while the resolve is in flight must
/// survive the reclaim save. The save applies the resolve to the record
/// re-read under the CAS, so it cannot write back the pre-resolve snapshot.
#[tokio::test]
async fn concurrent_write_during_resolve_survives_the_save() {
    let (store, _before) = seeded_room("resolving").await;
    let serve = serve_config();
    let racer = store.clone();
    let decision = handle_abandoned_resolve(
        &store,
        &serve,
        "r1".to_owned(),
        "i1".to_owned(),
        |_url: String, _name: Option<String>| async move {
            bakawatch_realtime::room::store::room_state_update(&racer, "r1", |state| {
                state.empty_since = Some(from_unix_millis(42));
                Ok::<(), std::convert::Infallible>(())
            })
            .await
            .expect("concurrent write");
            Ok::<ResolvedMedia, ResolveFailure>(ready_media())
        },
    )
    .await;
    assert_eq!(decision, ReclaimDecision::Requeued);
    let room = store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room saved");
    assert_eq!(
        room.empty_since,
        Some(from_unix_millis(42)),
        "concurrent write was lost"
    );
    assert_eq!(saved_item(&store).await.ingest_status, "ready");
}

/// SYNC-285: the first-play resolve (`resolve_item_once`) has the same
/// window. A WS write that lands while the resolver runs must survive the
/// save that follows it.
#[tokio::test]
async fn first_play_concurrent_write_during_resolve_survives() {
    let (store, _before) = seeded_room("resolving").await;
    let serve = serve_config();
    let allow = bakawatch_realtime::resolve::live::allowlist(&serve);
    let target = bakawatch_realtime::resolve::first_play::FirstPlayTarget {
        serve: &serve,
        allow: &allow,
        actor_id: Some("u1"),
        room_id: "r1",
        item_id: "i1",
    };
    let racer = store.clone();
    let outcome = Box::pin(bakawatch_realtime::resolve::first_play::resolve_item_once(
        &store,
        &bakawatch_egress::dns::SystemDns,
        &target,
        |_url: String, _name: Option<String>| async move {
            bakawatch_realtime::room::store::room_state_update(&racer, "r1", |state| {
                state.empty_since = Some(from_unix_millis(42));
                Ok::<(), std::convert::Infallible>(())
            })
            .await
            .expect("concurrent write");
            Ok::<ResolvedMedia, ResolveFailure>(ready_media())
        },
    ))
    .await;
    assert!(
        matches!(
            outcome,
            bakawatch_realtime::resolve::first_play::ResolveOnce::Applied(_)
        ),
        "resolve must apply"
    );
    let room = store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room saved");
    assert_eq!(
        room.empty_since,
        Some(from_unix_millis(42)),
        "concurrent write was lost"
    );
    assert_eq!(saved_item(&store).await.ingest_status, "ready");
}
