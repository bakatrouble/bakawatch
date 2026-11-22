//! Caption-track mint coverage: YouTube timedtext tracks are rewritten to
//! same-origin proxy URLs, other tracks pass through raw, and a failed
//! caption mint drops the track without failing the item.

use super::*;
use bakasync_domain::media::{AudioTrack, TrackKind};
use bakasync_domain::state::RoomState;
use serde_json::Value;

/// Signed-URL-shaped YouTube timedtext caption source.
const TIMEDTEXT_EN: &str = "https://www.youtube.com/api/timedtext?v=abc123&caps=asr&xoaf=1&hl=en&ip=1.2.3.4&expire=1900000000&sparams=ip%2Cexpire&signature=AAA&key=yt8&kind=asr&lang=en&fmt=vtt";

fn caption_track(id: &str, src: &str, lang: &str) -> TextTrack {
    TextTrack {
        id: id.to_owned(),
        src: src.to_owned(),
        label: lang.to_owned(),
        language: Some(lang.to_owned()),
        kind: TrackKind::Captions,
        track_type: "vtt".to_owned(),
        is_default: false,
        needs_mint: true,
    }
}

fn wire_srcs(state: &RoomState) -> Vec<String> {
    state.playlist[0]
        .extra
        .get("textTracks")
        .expect("textTracks on the item")
        .as_array()
        .expect("textTracks is an array")
        .iter()
        .map(|t| {
            t.get("src")
                .and_then(Value::as_str)
                .expect("track src")
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn timedtext_track_is_proxied_same_origin() {
    let Some((_server, store)) = crate::realtime::token_store().await else {
        return;
    };
    let allow = AllowList::empty();
    let tracks = vec![caption_track("en-1", TIMEDTEXT_EN, "en")];
    let out = mint_caption_tracks(&store, &FakeDns, tracks, &target(&allow)).await;
    assert_eq!(out.len(), 1);
    let token = out[0]
        .src
        .strip_prefix(PROXY_PATH_PREFIX)
        .expect("same-origin proxy src");
    assert!(!out[0].needs_mint, "minted tracks clear needs_mint");
    let payload = store.token_get(token).await.expect("get").expect("present");
    assert_eq!(payload.url, TIMEDTEXT_EN);
    assert_eq!(payload.room_id.as_deref(), Some("r1"));
    assert_eq!(payload.media_id.as_deref(), Some("i1"));
}

#[tokio::test]
async fn non_youtube_track_stays_raw() {
    let Some((_server, store)) = crate::realtime::token_store().await else {
        return;
    };
    let allow = AllowList::empty();
    let tracks = vec![caption_track("en-1", "https://cdn.example/en.vtt", "en")];
    let out = mint_caption_tracks(&store, &FakeDns, tracks, &target(&allow)).await;
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].src, "https://cdn.example/en.vtt");
    assert!(out[0].needs_mint, "untouched tracks keep needs_mint");
    assert!(
        store
            .by_url_get(&url_sha256_hex("https://cdn.example/en.vtt"))
            .await
            .expect("get")
            .is_none(),
        "non-YouTube tracks mint nothing"
    );
}

#[tokio::test]
async fn unmintable_timedtext_is_dropped_not_leaked() {
    // m.youtube.com matches the timedtext predicate but FakeDns cannot
    // resolve it, so the SSRF gate refuses the mint.
    let Some((_server, store)) = crate::realtime::token_store().await else {
        return;
    };
    let allow = AllowList::empty();
    let tracks = vec![caption_track(
        "en-1",
        "https://m.youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt",
        "en",
    )];
    let out = mint_caption_tracks(&store, &FakeDns, tracks, &target(&allow)).await;
    assert!(out.is_empty(), "failed mint drops the track");
}

#[tokio::test]
async fn finalized_item_carries_proxied_captions_on_the_wire() {
    let Some((_server, store)) = crate::realtime::token_store().await else {
        return;
    };
    let mut state = seeded_state("https://example.com/watch?v=1", "", "resolving");
    let mut media = relay_media("https://cdn.example/v.mp4");
    media.text_tracks = vec![
        caption_track("en-1", TIMEDTEXT_EN, "en"),
        caption_track("es-1", "https://cdn.example/es.vtt", "es"),
    ];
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
    assert_eq!(state.playlist[0].ingest_status, "ready");
    let srcs = wire_srcs(&state);
    assert_eq!(srcs.len(), 2);
    assert!(
        srcs[0].starts_with(PROXY_PATH_PREFIX),
        "timedtext is same-origin: {}",
        srcs[0]
    );
    assert_eq!(srcs[1], "https://cdn.example/es.vtt");
    assert!(
        !srcs.iter().any(|s| s.contains("youtube.com")),
        "no raw youtube URL on the wire: {srcs:?}"
    );
}

#[tokio::test]
async fn direct_item_still_proxies_timedtext() {
    let Some((_server, store)) = crate::realtime::token_store().await else {
        return;
    };
    let mut state = seeded_state("https://cdn.example/v.mp4", "", "resolving");
    let mut media = direct_media("https://cdn.example/v.mp4");
    media.text_tracks = vec![caption_track("en-1", TIMEDTEXT_EN, "en")];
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
    // Direct playback keeps its raw playable URL; only captions are proxied.
    assert_eq!(state.playlist[0].playable_url, "https://cdn.example/v.mp4");
    let srcs = wire_srcs(&state);
    assert_eq!(srcs.len(), 1);
    assert!(srcs[0].starts_with(PROXY_PATH_PREFIX));
}

fn audio_track(
    id: &str,
    label: &str,
    lang: &str,
    is_default: bool,
    auto_dubbed: bool,
) -> AudioTrack {
    AudioTrack {
        id: id.to_owned(),
        label: label.to_owned(),
        language: Some(lang.to_owned()),
        is_default,
        auto_dubbed,
    }
}

#[tokio::test]
async fn finalized_item_carries_audio_tracks_on_the_wire() {
    let Some((_server, store)) = crate::realtime::token_store().await else {
        return;
    };
    let mut state = seeded_state("https://example.com/watch?v=1", "", "resolving");
    let mut media = relay_media("https://cdn.example/master.m3u8");
    media.audio_tracks = vec![
        audio_track("a-en", "American English", "en-US", true, false),
        audio_track("a-ar", "Arabic", "ar", false, true),
    ];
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
    let tracks = state.playlist[0]
        .extra
        .get("audioTracks")
        .expect("audioTracks on the item")
        .as_array()
        .expect("audioTracks is an array");
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["id"], "a-en");
    assert_eq!(tracks[0]["label"], "American English");
    assert_eq!(tracks[0]["language"], "en-US");
    assert_eq!(tracks[0]["isDefault"], true);
    assert_eq!(tracks[1]["id"], "a-ar");
}
