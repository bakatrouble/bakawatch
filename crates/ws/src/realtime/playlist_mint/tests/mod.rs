use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use bakasync_domain::media::{
    PairedAudio, PairedHls, PairedVideo, SourceKind, TextTrack, build_paired_master,
};
use bakasync_domain::safety::{DnsLookup, DnsLookupError};
use bakasync_domain::state::{OwnerKind, PlaylistItem, create_room_state};
use bakasync_domain::tokens::PROXY_PATH_PREFIX;
use bakasync_domain::tokens::url_sha256_hex;

use bakasync_store::valkey::Store;

mod caption_tracks;
mod paired;

async fn token_store() -> Option<(super::super::kevy_server::KevyServer, Store)> {
    super::super::token_store().await
}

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

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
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

fn serve_config() -> WsConfig {
    WsConfig::test_config()
}

fn target(allow: &AllowList) -> MintTarget<'_> {
    MintTarget {
        room_id: "r1".to_owned(),
        item_id: "i1".to_owned(),
        allow,
        now_ms: 1_000_000,
    }
}

#[tokio::test]
async fn relay_item_resolves_to_proxy_playable() {
    let Some((_server, store)) = token_store().await else {
        return;
    };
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
    let Some((_server, store)) = token_store().await else {
        return;
    };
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
    let Some((_server, store)) = token_store().await else {
        return;
    };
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
async fn retry_path_mints_relay_too() {
    use super::super::playlist_cmd::retry_reset;
    let Some((_server, store)) = token_store().await else {
        return;
    };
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
    let Some((_server, store)) = token_store().await else {
        return;
    };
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
