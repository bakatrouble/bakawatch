use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::media::proxy::store::MemoryTokenStore;
use crate::media::resolve::{PlaybackMode, SourceKind, TextTrack};
use crate::media::url_safety::dns::DnsLookupError;
use crate::realtime::playlist_live::SyncOutcome;

#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
use crate::realtime::{OwnerKind, PlaylistItem, create_room_state};
use kevy_store::KevyStore;

/// Decode the flat advance envelope through the `ws::schema` struct, then run
/// the pure op — the same path the transport handler takes.
fn run_advance(
    state: &mut RoomState,
    item_id: &str,
    reason: &str,
    can_mutate: bool,
) -> Result<SyncOutcome, crate::realtime::playlist_cmd::PlaylistCmdError> {
    let envelope = serde_json::json!({
        "type": "playlist:advance",
        "itemId": item_id,
        "reason": reason,
    });
    let cmd = crate::ws::schema::decode_playlist_command("playlist:advance", &envelope)
        .map_err(|_| crate::realtime::playlist_cmd::PlaylistCmdError::BadPayload)?;
    crate::realtime::playlist_live::apply_sync_op(
        state,
        &cmd,
        &ctx(),
        &FakeDns,
        &AllowList::empty(),
        can_mutate,
    )
}

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, _hostname: &str) -> Result<Vec<std::net::IpAddr>, DnsLookupError> {
        Err(DnsLookupError::Failed("no network in tests".to_owned()))
    }
}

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
    // first-play resolve (SYNC-144/145/146).
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    state.playlist.push(PlaylistItem {
        id: "i0".to_owned(),
        name: "head".to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/head.mp4".to_owned(),
        playable_url: "https://cdn.example/head.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        extra: HashMap::new(),
    });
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
    state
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
        text_tracks: Vec::<TextTrack>::new(),
        audio_tracks: Vec::new(),
        is_live: false,
        paired_hls: None,
    }
}

async fn drive_with<F, Fut>(
    rooms: &FakeRooms,
    leases: &KevyStore,
    tokens: &MemoryTokenStore,
    serve: &ServeConfig,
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
    resolve_item_once(rooms, leases, tokens, &FakeDns, &target, resolve).await
}

fn drive<'a>(
    rooms: &'a FakeRooms,
    leases: &'a KevyStore,
    tokens: &'a MemoryTokenStore,
    serve: &'a ServeConfig,
    allow: &'a AllowList,
    calls: &'a Arc<AtomicU64>,
) -> impl Future<Output = ResolveOnce> + 'a {
    let hit = calls.clone();
    drive_with(
        rooms,
        leases,
        tokens,
        serve,
        allow,
        move |url: String, _name: Option<String>| {
            hit.fetch_add(1, Ordering::SeqCst);
            assert_eq!(url, "https://cdn.example/x.mp4");
            async move { Ok::<ResolvedMedia, ResolveFailure>(ready_media()) }
        },
    )
}

fn saved_item(rooms: &FakeRooms) -> PlaylistItem {
    rooms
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
async fn advance_onto_resolving_item_resolves_once_and_ends_ready() {
    let mut state = seeded_state("resolving");
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    let SyncOutcome::Resolve { item_id, url, name } = outcome else {
        panic!("advancing onto a resolving item must ask for a resolve, got Done");
    };
    assert_eq!(item_id, "i1");
    assert_eq!(url, "https://cdn.example/x.mp4");
    assert_eq!(name.as_deref(), Some("seed"));
    assert_eq!(state.current_index, 0);

    let rooms = FakeRooms::default();
    rooms.save_room(&state).await.expect("seed");
    let leases = KevyStore::default();
    let tokens = MemoryTokenStore::with_clock(1_000);
    let serve = serve_config();
    let allow = AllowList::empty();
    let calls = Arc::new(AtomicU64::new(0));
    let first = drive(&rooms, &leases, &tokens, &serve, &allow, &calls).await;
    assert!(matches!(first, ResolveOnce::Applied(_)), "resolve must run");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let item = saved_item(&rooms);
    assert_eq!(item.ingest_status, "ready");
    assert_eq!(item.name, "Ready Title");
    assert_eq!(item.playable_url, "https://cdn.example/x.mp4");

    // Sequential second resolve sees `ready` and resolves nothing.
    let second = drive(&rooms, &leases, &tokens, &serve, &allow, &calls).await;
    assert!(matches!(second, ResolveOnce::Skipped));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "no second resolve");
}

#[tokio::test]
async fn advance_onto_ready_item_does_not_resolve() {
    let mut state = seeded_state("ready");
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    assert!(matches!(outcome, SyncOutcome::Done));

    let rooms = FakeRooms::default();
    rooms.save_room(&state).await.expect("seed");
    let calls = Arc::new(AtomicU64::new(0));
    let got = drive(
        &rooms,
        &KevyStore::default(),
        &MemoryTokenStore::with_clock(1_000),
        &serve_config(),
        &AllowList::empty(),
        &calls,
    )
    .await;
    assert!(matches!(got, ResolveOnce::Skipped));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "ready items never resolve");
}

#[tokio::test]
async fn advance_onto_error_item_does_not_resolve() {
    let mut state = seeded_state("error");
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    assert!(matches!(outcome, SyncOutcome::Done));

    let rooms = FakeRooms::default();
    rooms.save_room(&state).await.expect("seed");
    let calls = Arc::new(AtomicU64::new(0));
    let got = drive(
        &rooms,
        &KevyStore::default(),
        &MemoryTokenStore::with_clock(1_000),
        &serve_config(),
        &AllowList::empty(),
        &calls,
    )
    .await;
    assert!(matches!(got, ResolveOnce::Skipped));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "error items need retry");
}

#[tokio::test]
async fn advance_onto_local_resolving_item_without_url_does_not_resolve() {
    let mut state = seeded_state("resolving");
    state.playlist[1].source_kind = "local_file".to_owned();
    state.playlist[1].source_url.clear();
    let outcome = run_advance(&mut state, "i0", "skip", true).expect("advance applies");
    assert!(matches!(outcome, SyncOutcome::Done));
}

#[tokio::test]
async fn concurrent_resolves_run_only_once() {
    let rooms = FakeRooms::default();
    rooms
        .save_room(&seeded_state("resolving"))
        .await
        .expect("seed");
    let leases = KevyStore::default();
    let tokens = MemoryTokenStore::with_clock(1_000);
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
        resolve_item_once(
            &rooms,
            &leases,
            &tokens,
            &FakeDns,
            &target,
            slow(calls.clone()),
        ),
        resolve_item_once(
            &rooms,
            &leases,
            &tokens,
            &FakeDns,
            &target,
            slow(calls.clone()),
        ),
    );
    let applied = [first, second]
        .iter()
        .filter(|got| matches!(got, ResolveOnce::Applied(_)))
        .count();
    assert_eq!(applied, 1, "exactly one resolve applies");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one resolve total");
    assert_eq!(saved_item(&rooms).ingest_status, "ready");
}
