//! A Jellyfin item (SYNC-245): the master playlist, its stream copy and the
//! thumbnail all carry the server key upstream. The stored item must hold
//! only minted proxy paths, so the key never reaches a snapshot.

use super::*;
use super::{FakeDns, ctx, seeded_state, target};
use bakawatch_media::model::{MediaStream, SourceKind};

const KEY: &str = "KEY-SECRET-xyz-789";

#[tokio::test]
async fn jellyfin_item_stores_no_key_in_playable_streams_or_thumbnail() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let master = format!(
        "https://cdn.example/Videos/abc/master.m3u8?MediaSourceId=abc&VideoCodec=h264&ApiKey={KEY}"
    );
    let thumb = format!("https://cdn.example/Items/abc/Images/Primary?ApiKey={KEY}");
    let mut state = seeded_state("https://cdn.example/web/#/details?id=abc", "", "resolving");
    let media = ResolvedMedia {
        source_url: "https://cdn.example/web/#/details?id=abc".to_owned(),
        playable_url: master.clone(),
        title: "Show S01E02 – Pilot".to_owned(),
        duration_secs: Some(1200),
        author: None,
        playback_mode: PlaybackMode::Relay,
        source_kind: SourceKind::Direct,
        streams: vec![MediaStream {
            id: "default".to_owned(),
            src: master.clone(),
            height: None,
            label: "Transcoded".to_owned(),
            codecs: None,
            adaptive: true,
        }],
        default_stream_id: Some("default".to_owned()),
        text_tracks: Vec::new(),
        audio_tracks: Vec::new(),
        is_live: false,
        paired_hls: None,
        thumbnail_url: Some(thumb.clone()),
    };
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

    let item = &state.playlist[0];
    assert_eq!(item.ingest_status, "ready");
    assert!(item.playable_url.starts_with("/api/media/proxy/"));
    let stored_thumb = item
        .extra
        .get("thumbnailUrl")
        .and_then(|v| v.as_str())
        .expect("thumbnail stamped");
    assert!(
        stored_thumb.starts_with("/api/media/proxy/"),
        "{stored_thumb}"
    );
    let streams = item
        .extra
        .get("mediaStreams")
        .and_then(|v| v.as_array())
        .expect("streams kept");
    assert_eq!(streams[0]["src"], serde_json::json!(item.playable_url));

    let wire = serde_json::to_string(item).expect("item serializes");
    assert!(!wire.contains(KEY), "key in stored item: {wire}");
    assert!(!wire.contains("ApiKey"), "query in stored item: {wire}");
    assert!(!item.source_url.contains(KEY));
}
