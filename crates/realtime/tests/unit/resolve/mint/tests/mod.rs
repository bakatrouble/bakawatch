use bakawatch_egress::guard::{DnsLookup, DnsLookupError};
use bakawatch_media::model::{PairedAudio, PairedHls, PairedVideo, build_paired_master};
use bakawatch_realtime::resolve::mint::*;
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::room::{OwnerKind, PlaylistItem};
use bakawatch_schema::room::{TextTrack, create_room_state};
use bakawatch_store::repos::tokens::PROXY_PATH_PREFIX;
use bakawatch_store::repos::tokens::url_sha256_hex;

use bakawatch_egress::guard::AllowList;
use bakawatch_media::model::ResolveFailure;
use bakawatch_media::model::ResolvedMedia;
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::playlist::cmd::{PlaylistCmdError, PlaylistCtx};
use bakawatch_realtime::resolve::prepared::{apply_prepared, prepare_outcome};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::PlaybackMode;
use bakawatch_store::Store;
use bakawatch_store::repos::leases::ReclaimDecision;

mod caption_tracks;
mod jellyfin;
mod paired;

/// Mint then apply a resolver outcome to the item, in the order the live
/// first-play path runs it: `prepare_outcome` mints, `apply_prepared` writes.
async fn finalize_resolve<D>(
    state: &mut RoomState,
    store: &Store,
    dns: &D,
    outcome: Result<ResolvedMedia, ResolveFailure>,
    ctx: &PlaylistCtx<'_>,
    target: &MintTarget<'_>,
) -> Result<(), PlaylistCmdError>
where
    D: DnsLookup,
{
    let prepared = prepare_outcome(store, dns, outcome, target).await;
    apply_prepared(state, &target.item_id, &prepared, ctx)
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
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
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
        thumbnail_url: None,
        unavailable_text_tracks: Vec::new(),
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
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: "i1".to_owned(),
        name: "seed".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: String::new(),
        source_url: source_url.to_owned(),
        playable_url: playable.to_owned(),
        ingest_status: status.to_owned(),
        ..Default::default()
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

async fn live_rooms() -> Store {
    bakawatch_store::test_helpers::live_store().await
}

async fn saved_item(store: &Store) -> PlaylistItem {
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
    let store = bakawatch_store::test_helpers::live_store().await;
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
    let payload = store
        .tokens
        .token_get(token)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(payload.url, "https://cdn.example/v.mp4");
    assert_eq!(payload.room_id.as_deref(), Some("r1"));
    assert_eq!(payload.media_id.as_deref(), Some("i1"));
}

#[tokio::test]
async fn direct_item_keeps_direct_url() {
    let store = bakawatch_store::test_helpers::live_store().await;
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
            .tokens
            .by_url_get(&url_sha256_hex("https://cdn.example/v.mp4"))
            .await
            .expect("get")
            .is_none(),
        "direct plans mint nothing"
    );
}

#[tokio::test]
async fn private_relay_target_fails_closed() {
    let store = bakawatch_store::test_helpers::live_store().await;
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
    assert!(item.ingest_error.is_some());
    assert!(item.playable_url.is_empty(), "never a raw private URL");
}

#[tokio::test]
async fn retry_path_mints_relay_too() {
    use bakawatch_realtime::playlist::cmd::retry_reset;
    let store = bakawatch_store::test_helpers::live_store().await;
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
    let store = live_rooms().await;
    store
        .live
        .put_state(&seeded_state(
            "https://example.com/watch?v=1",
            "",
            "resolving",
        ))
        .await
        .expect("seed");
    let serve = serve_config();
    let allow = AllowList::empty();
    let decision = handle_abandoned_resolve_with_mint(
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
    let item = saved_item(&store).await;
    assert_eq!(item.ingest_status, "ready");
    assert!(item.playable_url.starts_with(PROXY_PATH_PREFIX));
}
