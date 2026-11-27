//! Resolve-on-first-play tests over the real store leases (live Valkey
//! plus in-memory SQLite), instead of a second fake.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use std::future::Future;

use bakawatch_egress::guard::{AllowList, DnsLookup, DnsLookupError};
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::playlist::cmd::{PlaylistCmdError, PlaylistCtx};
use bakawatch_realtime::resolve::first_play::{FirstPlayTarget, ResolveOnce, resolve_item_once};
use bakawatch_realtime::resolve::live::{SyncOutcome, apply_sync_op};
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::room::TextTrack;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState};
use bakawatch_schema::shared::PlaybackMode;
use bakawatch_schema::ws::ClientMessage;
use bakawatch_schema::ws::client::playlist_command_from_message;
use bakawatch_store::Store;
use bakawatch_store::test_helpers::live_store;

/// Decode the flat advance envelope through the `ws::schema` struct, then run
/// the pure op — the same path the transport handler takes.
fn run_advance(
    state: &mut RoomState,
    item_id: &str,
    reason: &str,
    can_mutate: bool,
) -> Result<SyncOutcome, PlaylistCmdError> {
    let envelope = serde_json::json!({
        "type": "playlist:advance",
        "itemId": item_id,
        "reason": reason,
    });
    let msg: ClientMessage =
        serde_json::from_value(envelope).map_err(|_| PlaylistCmdError::BadPayload)?;
    let cmd = playlist_command_from_message(&msg).map_err(|_| PlaylistCmdError::BadPayload)?;
    apply_sync_op(state, &cmd, &ctx(), can_mutate)
}

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, _hostname: &str) -> Result<Vec<std::net::IpAddr>, DnsLookupError> {
        Err(DnsLookupError::Failed("no network in tests".to_owned()))
    }
}

fn serve_config() -> WsConfig {
    WsConfig::test_config()
}

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: None,
        now_ms: 1_700_000_000_000,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn seeded_state(status: &str) -> RoomState {
    // A ready head item with the probed item behind it: queue order is
    // head-current, so `advance` onto the second item is what triggers the
    // first-play resolve.
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    state.playlist.push(PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: "i0".to_owned(),
        name: "head".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/head.mp4".to_owned(),
        playable_url: "https://cdn.example/head.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        ..Default::default()
    });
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
    state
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
        text_tracks: Vec::<TextTrack>::new(),
        audio_tracks: Vec::new(),
        is_live: false,
        paired_hls: None,
        thumbnail_url: None,
        unavailable_text_tracks: Vec::new(),
    }
}

async fn drive_with<F, Fut>(
    store: &Store,
    serve: &WsConfig,
    allow: &AllowList,
    resolve: F,
) -> ResolveOnce
where
    F: FnOnce(String, Option<String>) -> Fut,
    Fut: Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send,
{
    let target = FirstPlayTarget {
        serve,
        allow,
        actor_id: None,
        room_id: "r1",
        item_id: "i1",
    };
    resolve_item_once(store, &FakeDns, &target, resolve).await
}

fn drive<'a>(
    store: &'a Store,
    serve: &'a WsConfig,
    allow: &'a AllowList,
    calls: &'a Arc<AtomicU64>,
) -> impl Future<Output = ResolveOnce> + 'a {
    let hit = calls.clone();
    drive_with(
        store,
        serve,
        allow,
        move |url: String, _name: Option<String>| {
            hit.fetch_add(1, Ordering::SeqCst);
            assert_eq!(url, "https://cdn.example/x.mp4");
            async move { Ok::<ResolvedMedia, ResolveFailure>(ready_media()) }
        },
    )
}

async fn saved_item(store: &Store) -> PlaylistItem {
    store
        .live
        .get_state("r1")
        .await
        .expect("load")
        .expect("room saved")
        .playlist
        .iter()
        .find(|item| item.id == "i1")
        .expect("item kept")
        .clone()
}

#[tokio::test]
async fn advance_onto_resolving_item_resolves_once_and_ends_ready() {
    let mut state = seeded_state("resolving");
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    let SyncOutcome::Resolve { item_id, url, name } = outcome else {
        panic!("advancing onto a resolving item must ask for a resolve, got Done");
    };
    assert_eq!(item_id, "i1");
    assert_eq!(url, "https://cdn.example/x.mp4");
    assert_eq!(name.as_deref(), Some("seed"));

    let store = live_store().await;
    store.live.put_state(&state).await.expect("seed");
    let serve = serve_config();
    let allow = AllowList::empty();
    let calls = Arc::new(AtomicU64::new(0));
    let first = drive(&store, &serve, &allow, &calls).await;
    assert!(matches!(first, ResolveOnce::Applied(_)), "resolve must run");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let item = saved_item(&store).await;
    assert_eq!(item.ingest_status, "ready");
    assert_eq!(item.name, "Ready Title");
    assert_eq!(item.playable_url, "https://cdn.example/x.mp4");

    // Sequential second resolve sees `ready` and resolves nothing.
    let second = drive(&store, &serve, &allow, &calls).await;
    assert!(matches!(second, ResolveOnce::Skipped));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "no second resolve");
}

#[tokio::test]
async fn advance_onto_ready_item_does_not_resolve() {
    let store = live_store().await;
    let mut state = seeded_state("ready");
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    assert!(matches!(outcome, SyncOutcome::Done));

    store.live.put_state(&state).await.expect("seed");
    let calls = Arc::new(AtomicU64::new(0));
    let got = drive(&store, &serve_config(), &AllowList::empty(), &calls).await;
    assert!(matches!(got, ResolveOnce::Skipped));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "ready items never resolve");
}

#[tokio::test]
async fn advance_onto_error_item_does_not_resolve() {
    let store = live_store().await;
    let mut state = seeded_state("error");
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    assert!(matches!(outcome, SyncOutcome::Done));

    store.live.put_state(&state).await.expect("seed");
    let calls = Arc::new(AtomicU64::new(0));
    let got = drive(&store, &serve_config(), &AllowList::empty(), &calls).await;
    assert!(matches!(got, ResolveOnce::Skipped));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "error items need retry");
}

#[tokio::test]
async fn advance_onto_local_resolving_item_without_url_does_not_resolve() {
    let mut state = seeded_state("resolving");
    state.playlist[1].source_kind = bakawatch_schema::room::ItemSourceKind::LocalFile;
    state.playlist[1].source_url.clear();
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    assert!(matches!(outcome, SyncOutcome::Done));
}

#[tokio::test]
async fn concurrent_resolves_run_only_once() {
    let store = live_store().await;
    store
        .live
        .put_state(&seeded_state("resolving"))
        .await
        .expect("seed");
    let serve = serve_config();
    let allow = AllowList::empty();
    let calls = Arc::new(AtomicU64::new(0));
    // Slow resolver forces the two advances to overlap while `resolving`.
    let slow = |calls: Arc<AtomicU64>| {
        move |url: String, _name: Option<String>| {
            calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(url, "https://cdn.example/x.mp4");
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                Ok::<ResolvedMedia, ResolveFailure>(ready_media())
            }
        }
    };
    let target = FirstPlayTarget {
        serve: &serve,
        allow: &allow,
        actor_id: None,
        room_id: "r1",
        item_id: "i1",
    };
    let (first, second) = tokio::join!(
        resolve_item_once(&store, &FakeDns, &target, slow(calls.clone()),),
        resolve_item_once(&store, &FakeDns, &target, slow(calls.clone()),),
    );
    let applied = [first, second]
        .iter()
        .filter(|got| matches!(got, ResolveOnce::Applied(_)))
        .count();
    assert_eq!(applied, 1, "exactly one resolve applies");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one resolve total");
    assert_eq!(saved_item(&store).await.ingest_status, "ready");
}
