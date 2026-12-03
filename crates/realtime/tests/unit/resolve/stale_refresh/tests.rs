//! Stale-refresh hook tests: fake rooms/tokens/DNS/clock/resolver, a real
//! `Fanout` for the snapshot. No sleeps for time travel:
//! the fake clock jumps past the cooldown; snapshot receives (with a bounded
//! wait for the spawned task) prove the refresh landed.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::time::timeout;

use bakawatch_egress::guard::DnsLookupError;
use bakawatch_realtime::resolve::stale_refresh::*;
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem};
use bakawatch_schema::room::{TextTrack, TrackKind};
use bakawatch_schema::shared::PlaybackMode;
use bakawatch_schema::ws::ServerMessage;

use bakawatch_realtime::hub::fanout::Fanout;
use bakawatch_schema::shared::FanoutEvent;
use tokio::sync::broadcast;

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_media::model::ResolveFailure;
use bakawatch_media::model::ResolvedMedia;
use bakawatch_store::Store;
use bakawatch_store::repos::tokens::{ProxyPayload, StaleRefreshHook};
use std::sync::Arc;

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
    fresh_track_id: String,
    fail: bool,
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake of an async trait for hermetic tests; nothing to await."
)]
impl StaleResolve for FakeResolve {
    async fn resolve(
        &self,
        url: String,
        _name: Option<String>,
    ) -> Result<ResolvedMedia, ResolveFailure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err(ResolveFailure::MetadataFailed(
                "expired upstream".to_owned(),
            ));
        }
        Ok(ResolvedMedia {
            sponsor_segments: Vec::new(),
            chapters: Vec::new(),
            source_url: url,
            playable_url: self.fresh_playable.clone(),
            title: "Refreshed Title".to_owned(),
            duration_secs: Some(100),
            author: None,
            playback_mode: PlaybackMode::Relay,
            source_kind: SourceKind::Extracted,
            streams: Vec::new(),
            default_stream_id: None,
            text_tracks: vec![TextTrack {
                id: self.fresh_track_id.clone(),
                src: "https://cdn.example/fresh.vtt".to_owned(),
                label: "Fresh".to_owned(),
                language: None,
                kind: TrackKind::Subtitles,
                track_type: "vtt".to_owned(),
                is_default: true,
                fonts: Vec::new(),
                needs_mint: false,
            }],
            audio_tracks: Vec::new(),
            is_live: false,
            paired_hls: None,
            thumbnail_url: None,
            unavailable_text_tracks: Vec::new(),
        })
    }
}

type TestHook = StaleRefresh<FakeDns, FakeResolve, FakeClock>;

struct Fixture {
    hook: TestHook,
    store: Store,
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

async fn seeded_rooms(store: &Store) {
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    state.playlist.push(PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: "i1".to_owned(),
        name: "seed".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "relay".to_owned(),
        source_url: "https://example.com/watch?v=1".to_owned(),
        playable_url: "/api/media/proxy/old-token".to_owned(),
        ingest_status: "ready".to_owned(),
        ..Default::default()
    });
    store.live.put_state(&state).await.expect("seed room");
}

async fn fixture(store: Store) -> Fixture {
    fixture_with(store, false).await
}

async fn fixture_with(store: Store, fail: bool) -> Fixture {
    seeded_rooms(&store).await;
    let fanout = Fanout::new(16);
    let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
    let calls = Arc::new(AtomicU64::new(0));
    let hook = StaleRefresh::new(StaleRefreshTarget {
        store: store.clone(),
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
            fresh_track_id: "fresh-1".to_owned(),
            fail,
        },
    });
    Fixture {
        hook,
        store,
        fanout,
        clock,
        calls,
    }
}

async fn saved_playable(store: &Store) -> String {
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
        .playable_url
        .clone()
}

/// Returns the first room snapshot where item `i1` has the given ingest status.
async fn snapshot_with_status(
    rx: &mut broadcast::Receiver<FanoutEvent>,
    status: &str,
) -> FanoutEvent {
    loop {
        let event = timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("snapshot fanned out")
            .expect("fanout live");
        let ServerMessage::RoomSnapshot(snapshot) = &event.value else {
            continue;
        };
        if snapshot
            .payload
            .state
            .playlist
            .iter()
            .any(|item| item.id == "i1" && item.ingest_status == status)
        {
            return event;
        }
    }
}

#[tokio::test]
async fn stale_payload_triggers_one_refresh_and_playable_changes() {
    let tokens = bakawatch_store::test_helpers::live_store().await;
    let f = fixture(tokens).await;
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    let event = snapshot_with_status(&mut rx, "ready").await.value;
    assert_eq!(f.calls.load(Ordering::SeqCst), 1, "exactly one re-resolve");
    let playable = saved_playable(&f.store).await;
    assert_ne!(playable, "/api/media/proxy/old-token");
    assert!(
        playable.starts_with(bakawatch_store::repos::tokens::PROXY_PATH_PREFIX),
        "same-origin proxy playable: {playable}"
    );
    assert_eq!(event.message_type(), "room:snapshot");
    let ServerMessage::RoomSnapshot(snapshot) = event else {
        panic!("expected room:snapshot");
    };
    assert_eq!(snapshot.payload.state.playlist[0].playable_url, playable);
}

#[tokio::test]
async fn refresh_replaces_the_items_tracks_not_only_its_playable_url() {
    let tokens = bakawatch_store::test_helpers::live_store().await;
    let f = fixture(tokens).await;
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    snapshot_with_status(&mut rx, "ready").await;
    let saved = f
        .store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room saved");
    let item = saved
        .playlist
        .iter()
        .find(|item| item.id == "i1")
        .expect("item kept");
    assert_eq!(item.text_tracks[0].id, "fresh-1");
}

#[tokio::test]
async fn second_stale_within_cooldown_starts_no_second_refresh() {
    let tokens = bakawatch_store::test_helpers::live_store().await;
    let f = fixture(tokens).await;
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    snapshot_with_status(&mut rx, "ready").await;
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
    snapshot_with_status(&mut rx, "ready").await;
    assert_eq!(f.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn payload_without_room_or_item_ids_does_not_refresh() {
    let tokens = bakawatch_store::test_helpers::live_store().await;
    let f = fixture(tokens).await;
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
    assert_eq!(saved_playable(&f.store).await, "/api/media/proxy/old-token");
}

#[tokio::test]
async fn refreshed_token_is_served() {
    let tokens = bakawatch_store::test_helpers::live_store().await;
    let f = fixture(tokens).await;
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    snapshot_with_status(&mut rx, "ready").await;
    let playable = saved_playable(&f.store).await;
    let token = playable
        .strip_prefix(bakawatch_store::repos::tokens::PROXY_PATH_PREFIX)
        .expect("same-origin proxy playable");
    // The proxy handler loads this key: present means the token is served.
    let payload = f
        .store
        .tokens
        .token_get(token)
        .await
        .expect("token store reads")
        .expect("refreshed token present");
    assert_eq!(payload.url, "https://cdn.example/fresh.mp4");
    assert_eq!(payload.room_id.as_deref(), Some("r1"));
    assert_eq!(payload.media_id.as_deref(), Some("i1"));
}

#[tokio::test]
async fn failed_refresh_marks_the_item_error_with_the_reason() {
    let tokens = bakawatch_store::test_helpers::live_store().await;
    let f = fixture_with(tokens, true).await;
    let mut rx = f.fanout.subscribe();
    f.hook
        .on_stale_upstream(&stale_payload(Some("r1"), Some("i1")))
        .await;
    // The room shows the refresh while it runs, then the failure.
    snapshot_with_status(&mut rx, "refreshing").await;
    snapshot_with_status(&mut rx, "error").await;
    let saved = f
        .store
        .live
        .get_state("r1")
        .await
        .expect("read")
        .expect("room saved");
    let item = saved
        .playlist
        .iter()
        .find(|item| item.id == "i1")
        .expect("item kept");
    assert_eq!(item.ingest_status, "error");
    assert!(
        item.ingest_error
            .as_deref()
            .is_some_and(|reason| reason.contains("expired upstream")),
        "reason kept: {:?}",
        item.ingest_error
    );
}
