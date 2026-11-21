use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use crate::media::proxy::store::MemoryTokenStore;
use crate::media::proxy::token::url_sha256_hex;
use crate::media::resolve::paired_hls::{PairedAudio, PairedHls, PairedVideo, build_paired_master};
use crate::media::resolve::{SourceKind, TextTrack};
use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};
use crate::realtime::{OwnerKind, PlaylistItem, create_room_state};

mod caption_tracks;

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<std::net::IpAddr>, DnsLookupError> {
        match hostname {
            "cdn.example" | "www.youtube.com" => {
                Ok(vec!["93.184.216.34".parse().expect("fixture ip")])
            }
            _ => Err(DnsLookupError::Failed(hostname.to_owned())),
        }
    }
}

fn relay_media(playable: &str) -> ResolvedMedia {
    ResolvedMedia {
        source_url: "https://example.com/watch?v=1".to_owned(),
        playable_url: playable.to_owned(),
        title: "Relay Title".to_owned(),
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
    }
}

fn direct_media(playable: &str) -> ResolvedMedia {
    let mut media = relay_media(playable);
    media.playback_mode = PlaybackMode::Direct;
    media.source_kind = SourceKind::Direct;
    media
}

fn seeded_state(source_url: &str, playable: &str, status: &str) -> RoomState {
    let mut state = create_room_state("r1", "u1", OwnerKind::User, 1_700_000_000_000);
    state.playlist.push(PlaylistItem {
        id: "i1".to_owned(),
        name: "seed".to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: String::new(),
        source_url: source_url.to_owned(),
        playable_url: playable.to_owned(),
        ingest_status: status.to_owned(),
        extra: HashMap::new(),
    });
    state
}

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: None,
        now_ms: 1_700_000_000_000,
        playlist_limit: 50,
        action_log_limit: 500,
    }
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

fn target<'a>(allow: &'a AllowList) -> MintTarget<'a> {
    MintTarget {
        room_id: "r1".to_owned(),
        item_id: "i1".to_owned(),
        allow,
        now_ms: 1_000_000,
    }
}

#[tokio::test]
async fn relay_item_resolves_to_proxy_playable() {
    let store = MemoryTokenStore::with_clock(1_000);
    let mut state = seeded_state("https://example.com/watch?v=1", "", "resolving");
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        &store,
        &FakeDns,
        Ok(relay_media("https://cdn.example/v.mp4")),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("applies");
    let item = &state.playlist[0];
    assert_eq!(item.ingest_status, "ready");
    assert_eq!(item.source_url, "https://example.com/watch?v=1");
    let token = item
        .playable_url
        .strip_prefix(PROXY_PATH_PREFIX)
        .expect("same-origin proxy playable");
    let payload = store.token_get(token).await.expect("get").expect("present");
    assert_eq!(payload.url, "https://cdn.example/v.mp4");
    assert_eq!(payload.room_id.as_deref(), Some("r1"));
    assert_eq!(payload.media_id.as_deref(), Some("i1"));
}

#[tokio::test]
async fn direct_item_keeps_direct_url() {
    let store = MemoryTokenStore::with_clock(1_000);
    let mut state = seeded_state("https://cdn.example/v.mp4", "", "resolving");
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        &store,
        &FakeDns,
        Ok(direct_media("https://cdn.example/v.mp4")),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("applies");
    assert_eq!(state.playlist[0].playable_url, "https://cdn.example/v.mp4");
    assert!(
        store
            .by_url_get(&url_sha256_hex("https://cdn.example/v.mp4"))
            .await
            .expect("get")
            .is_none(),
        "direct plans mint nothing"
    );
}

#[tokio::test]
async fn private_relay_target_fails_closed() {
    let store = MemoryTokenStore::with_clock(1_000);
    let mut state = seeded_state("http://192.168.1.20/v.mp4", "", "resolving");
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        &store,
        &FakeDns,
        Ok(relay_media("http://192.168.1.20/v.mp4")),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("error path still applies");
    let item = &state.playlist[0];
    assert_eq!(item.ingest_status, "error");
    assert!(item.extra.contains_key("ingestError"));
    assert!(item.playable_url.is_empty(), "never a raw private URL");
}

#[tokio::test]
async fn paired_hls_mints_only_the_master() {
    let store = MemoryTokenStore::with_clock(1_000);
    let mut state = seeded_state("https://example.com/watch?v=1", "", "resolving");
    let mut media = relay_media("https://cdn.example/master.m3u8");
    media.paired_hls = Some(PairedHls {
        videos: Vec::new(),
        audios: vec![public_audio("https://cdn.example/a.m3u8")],
        master_playlist: "#EXTM3U\n#PAIRED\n".to_owned(),
    });
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        &store,
        &FakeDns,
        Ok(media),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("applies");
    let token = state.playlist[0]
        .playable_url
        .strip_prefix(PROXY_PATH_PREFIX)
        .expect("same-origin proxy playable")
        .to_owned();
    let payload = store
        .token_get(&token)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(payload.playlist_body.as_deref(), Some("#EXTM3U\n#PAIRED\n"));
    assert_eq!(payload.url, "https://cdn.example/master.m3u8");
}

fn public_video(id: &str, height: u32, src: &str) -> PairedVideo {
    PairedVideo {
        id: id.to_owned(),
        src: src.to_owned(),
        height,
        width: Some(height * 16 / 9),
        bandwidth: 1,
        codec: "avc1.640028".to_owned(),
    }
}

fn public_audio(src: &str) -> PairedAudio {
    PairedAudio {
        id: "a".to_owned(),
        src: src.to_owned(),
        codec: "mp4a.40.2".to_owned(),
        language: Some("en".to_owned()),
        label: "English".to_owned(),
    }
}

async fn finalized_paired_body(
    store: &MemoryTokenStore,
    master: String,
    videos: Vec<PairedVideo>,
    audio: PairedAudio,
) -> String {
    let mut state = seeded_state("https://example.com/watch?v=1", "", "resolving");
    let mut media = relay_media("https://cdn.example/master.m3u8");
    media.paired_hls = Some(PairedHls {
        master_playlist: master,
        videos,
        audios: vec![audio],
    });
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        store,
        &FakeDns,
        Ok(media),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("applies");
    assert_eq!(state.playlist[0].ingest_status, "ready");
    let token = state.playlist[0]
        .playable_url
        .strip_prefix(PROXY_PATH_PREFIX)
        .expect("same-origin proxy playable")
        .to_owned();
    store
        .token_get(&token)
        .await
        .expect("get")
        .expect("present")
        .playlist_body
        .expect("synthetic body")
}

#[tokio::test]
async fn paired_master_children_become_proxy_urls() {
    let store = MemoryTokenStore::with_clock(1_000);
    let videos = vec![
        public_video("v720", 720, "https://cdn.example/v720.m3u8"),
        public_video("v360", 360, "https://cdn.example/v360.m3u8"),
    ];
    let audio = public_audio("https://cdn.example/a.m3u8");
    let master = build_paired_master(&videos, std::slice::from_ref(&audio));
    let body = finalized_paired_body(&store, master, videos, audio).await;
    assert!(
        !body.contains("https://") && !body.contains("http://"),
        "no raw child URL: {body}"
    );
    assert!(
        body.contains(PROXY_PATH_PREFIX),
        "children are proxy URLs: {body}"
    );
    assert!(body.contains("#EXT-X-STREAM-INF"), "variants kept: {body}");
}

#[tokio::test]
async fn paired_master_private_child_is_dropped_not_leaked() {
    let store = MemoryTokenStore::with_clock(1_000);
    let videos = vec![public_video("v720", 720, "https://cdn.example/v720.m3u8")];
    let audio = public_audio("https://cdn.example/a.m3u8");
    let mut master = build_paired_master(&videos, std::slice::from_ref(&audio));
    master.push_str(
        "#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1920x1080\nhttp://192.168.1.20/v1080.m3u8\n",
    );
    let body = finalized_paired_body(&store, master, videos, audio).await;
    assert!(!body.contains("192.168"), "private URL dropped: {body}");
    assert!(
        !body.contains("https://") && !body.contains("http://"),
        "no raw child URL: {body}"
    );
    assert!(
        body.contains("PROXY-BLOCKED"),
        "blocked child leaves a comment: {body}"
    );
    assert!(
        body.contains(PROXY_PATH_PREFIX),
        "public children still proxied: {body}"
    );
}

#[tokio::test]
async fn retry_path_mints_relay_too() {
    use super::super::playlist_cmd::retry_reset;
    let store = MemoryTokenStore::with_clock(1_000);
    let mut state = seeded_state(
        "https://example.com/watch?v=1",
        "https://cdn.example/old.mp4",
        "ready",
    );
    retry_reset(&mut state, "i1", &ctx()).expect("reset");
    let allow = AllowList::empty();
    finalize_resolve(
        &mut state,
        &store,
        &FakeDns,
        Ok(relay_media("https://cdn.example/new.mp4")),
        &ctx(),
        &target(&allow),
    )
    .await
    .expect("applies");
    let item = &state.playlist[0];
    assert_eq!(item.ingest_status, "ready");
    assert_ne!(item.playable_url, "https://cdn.example/old.mp4");
    assert!(item.playable_url.starts_with(PROXY_PATH_PREFIX));
}

#[tokio::test]
async fn reclaim_path_mints_relay_too() {
    let rooms = FakeRooms::default();
    rooms.rooms.lock().expect("rooms").insert(
        "r1".to_owned(),
        seeded_state("https://example.com/watch?v=1", "", "resolving"),
    );
    let store = MemoryTokenStore::with_clock(1_000);
    let serve = serve_config();
    let allow = AllowList::empty();
    let decision = handle_abandoned_resolve_with_mint(
        &rooms,
        &store,
        &FakeDns,
        &serve,
        target(&allow),
        |_url: String, _name: Option<String>| async move {
            Ok::<ResolvedMedia, ResolveFailure>(relay_media("https://cdn.example/v.mp4"))
        },
    )
    .await;
    assert_eq!(decision, ReclaimDecision::Requeued);
    let item = saved_item(&rooms);
    assert_eq!(item.ingest_status, "ready");
    assert!(item.playable_url.starts_with(PROXY_PATH_PREFIX));
}
