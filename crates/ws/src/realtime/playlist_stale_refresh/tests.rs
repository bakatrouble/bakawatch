//! Stale-refresh hook tests: fake rooms/tokens/DNS/clock/resolver, a real
//! [`Fanout`](crate::ws::Fanout) for the snapshot. No sleeps for time travel:
//! the fake clock jumps past the cooldown; snapshot receives (with a bounded
//! wait for the spawned task) prove the refresh landed.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::time::timeout;

use super::*;
use crate::realtime::{OwnerKind, PlaylistItem, create_room_state};
use bakasync_domain::media::{PlaybackMode, SourceKind, TextTrack};
use bakasync_domain::safety::DnsLookupError;

use bakasync_store::valkey::Store;

#[derive(Debug, Default, Clone)]
struct FakeRooms {
    rooms: Arc<Mutex<HashMap<String, RoomState>>>,
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl ReclaimRoomStore for FakeRooms {
    type Error = String;

    async fn load_room(&self, room_id: &str) -> Result<Option<RoomState>, String> {
        Ok(self.rooms.lock().expect("rooms lock").get(room_id).cloned())
    }

    async fn save_room(&self, state: &RoomState) -> Result<(), String> {
        self.rooms
            .lock()
            .expect("rooms lock")
            .insert(state.room_id.clone(), state.clone());
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<std::net::IpAddr>, DnsLookupError> {
        match hostname {
            "cdn.example" => Ok(vec!["93.184.216.34".parse().expect("fixture ip")]),
            _ => Err(DnsLookupError::Failed(hostname.to_owned())),
        }
    }
}

#[derive(Clone, Debug)]
struct FakeClock(Arc<AtomicU64>);

impl StaleClock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Debug)]
struct FakeResolve {
    calls: Arc<AtomicU64>,
    fresh_playable: String,
}

#[allow(clippy::unused_async_trait_impl)] // fake of an async trait for hermetic tests; nothing to await.
impl StaleResolve for FakeResolve {
    async fn resolve(
        &self,
        url: String,
        _name: Option<String>,
    ) -> Result<ResolvedMedia, ResolveFailure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(ResolvedMedia {
            source_url: url,
            playable_url: self.fresh_playable.clone(),
            title: "Refreshed Title".to_owned(),
            duration_secs: Some(100),
            author: None,
            playback_mode: PlaybackMode::Relay,
            source_kind: SourceKind::Extracted,
            streams: Vec::new(),
            default_stream_id: None,
            text_tracks: Vec::<TextTrack>::new(),
            audio_tracks: Vec::new(),
            is_live: false,
            paired_hls: None,
        })
    }
}

type TestHook = StaleRefresh<FakeRooms, Store, FakeDns, FakeResolve, FakeClock>;

struct Fixture {
    hook: TestHook,
    rooms: FakeRooms,
    tokens: Store,
    fanout: Fanout,
    clock: Arc<AtomicU64>,
    calls: Arc<AtomicU64>,
}

fn stale_payload(room: Option<&str>, item: Option<&str>) -> ProxyPayload {
    ProxyPayload {
        url: "https://cdn.example/stale.mp4".to_owned(),
        playlist_body: None,
        referer: None,
        user_agent: None,
        room_id: room.map(str::to_owned),
        media_id: item.map(str::to_owned),
        created_at_ms: 1_000,
    }
}

fn seeded_rooms() -> FakeRooms {
    let rooms = FakeRooms::default();
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    state.playlist.push(PlaylistItem {
        id: "i1".to_owned(),
        name: "seed".to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: "relay".to_owned(),
        source_url: "https://example.com/watch?v=1".to_owned(),
        playable_url: "/api/media/proxy/old-token".to_owned(),
        ingest_status: "ready".to_owned(),
        extra: HashMap::new(),
    });
    rooms
        .rooms
        .lock()
        .expect("rooms lock")
        .insert("r1".to_owned(), state);
    rooms
}

fn fixture(tokens: Store) -> Fixture {
    let rooms = seeded_rooms();
    let fanout = Fanout::new(16);
    let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
    let calls = Arc::new(AtomicU64::new(0));
    let hook = StaleRefresh::new(StaleRefreshTarget {
        rooms: rooms.clone(),
        tokens: tokens.clone(),
        dns: FakeDns,
        fanout: fanout.clone(),
        allow: AllowList::empty(),
        youtube_iframe_default: false,
        playlist_limit: 50,
        action_log_limit: 500,
        clock: FakeClock(clock.clone()),
        resolve: FakeResolve {
            calls: calls.clone(),
            fresh_playable: "https://cdn.example/fresh.mp4".to_owned(),
        },
    });
    Fixture {
        hook,
        rooms,
        tokens,
        fanout,
        clock,
        calls,
    }
}

fn saved_playable(rooms: &FakeRooms) -> String {
    rooms
        .rooms
        .lock()
        .expect("rooms lock")
        .get("r1")
        .expect("room saved")
        .playlist
        .iter()
        .find(|item| item.id == "i1")
        .expect("item kept")
        .playable_url
        .clone()
}

#[tokio::test]
async fn stale_payload_triggers_one_refresh_and_playable_changes() {
    let Some((_server, tokens)) = crate::realtime::token_store().await else {
        return;
    };
    let f = fixture(tokens);
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    let event = timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("snapshot fanned out")
        .expect("fanout live")
        .value;
    assert_eq!(f.calls.load(Ordering::SeqCst), 1, "exactly one re-resolve");
    let playable = saved_playable(&f.rooms);
    assert_ne!(playable, "/api/media/proxy/old-token");
    assert!(
        playable.starts_with(super::super::playlist_mint::PROXY_PATH_PREFIX),
        "same-origin proxy playable: {playable}"
    );
    assert_eq!(event["type"], "room:snapshot");
    assert_eq!(
        event["payload"]["state"]["playlist"][0]["playableUrl"],
        playable
    );
}

#[tokio::test]
async fn second_stale_within_cooldown_starts_no_second_refresh() {
    let Some((_server, tokens)) = crate::realtime::token_store().await else {
        return;
    };
    let f = fixture(tokens);
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("first snapshot")
        .expect("fanout live");
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);

    // 59 s later: still inside the 60 s cooldown, no second refresh.
    f.clock.fetch_add(59_000, Ordering::SeqCst);
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    assert!(
        timeout(Duration::from_millis(200), rx.recv())
            .await
            .is_err(),
        "no snapshot inside the cooldown"
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 1, "no second re-resolve");

    // Past the cooldown: the next stale response refreshes again.
    f.clock.fetch_add(2_000, Ordering::SeqCst);
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("second snapshot")
        .expect("fanout live");
    assert_eq!(f.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn payload_without_room_or_item_ids_does_not_refresh() {
    let Some((_server, tokens)) = crate::realtime::token_store().await else {
        return;
    };
    let f = fixture(tokens);
    let mut rx = f.fanout.subscribe();
    for payload in [
        stale_payload(None, Some("i1")),
        stale_payload(Some("r1"), None),
        stale_payload(None, None),
    ] {
        f.hook.on_stale_upstream(&payload).await;
    }
    assert!(
        timeout(Duration::from_millis(200), rx.recv())
            .await
            .is_err(),
        "no snapshot without ids"
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 0, "resolver never ran");
    assert_eq!(saved_playable(&f.rooms), "/api/media/proxy/old-token");
}

#[tokio::test]
async fn refreshed_token_is_served() {
    let Some((_server, tokens)) = crate::realtime::token_store().await else {
        return;
    };
    let f = fixture(tokens);
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("snapshot fanned out")
        .expect("fanout live");
    let playable = saved_playable(&f.rooms);
    let token = playable
        .strip_prefix(super::super::playlist_mint::PROXY_PATH_PREFIX)
        .expect("same-origin proxy playable");
    // The proxy handler loads this key: present means the token is served.
    let payload = f
        .tokens
        .token_get(token)
        .await
        .expect("token store reads")
        .expect("refreshed token present");
    assert_eq!(payload.url, "https://cdn.example/fresh.mp4");
    assert_eq!(payload.room_id.as_deref(), Some("r1"));
    assert_eq!(payload.media_id.as_deref(), Some("i1"));
}
