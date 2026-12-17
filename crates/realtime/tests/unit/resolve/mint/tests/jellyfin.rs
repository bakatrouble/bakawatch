//! A Jellyfin item: the master playlist, its stream copy and the
//! thumbnail all carry the server key upstream. The stored item must hold
//! only minted proxy paths, so the key never reaches a snapshot.

use super::*;
use super::{FakeDns, ctx, relay_media, seeded_state, target};
use bakawatch_egress::guard::AllowList;
use bakawatch_media::model::ResolvedMedia;
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::room::{AudioTrack, MediaStream, TextTrack, TrackKind};
use bakawatch_schema::shared::PlaybackMode;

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
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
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
        unavailable_text_tracks: Vec::new(),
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
    let stored_thumb = item.thumbnail_url.as_deref().expect("thumbnail stamped");
    assert!(
        stored_thumb.starts_with("/api/media/proxy/"),
        "{stored_thumb}"
    );
    let streams = serde_json::to_value(&item.media_streams).expect("streams");
    let streams = streams.as_array().expect("streams kept");
    assert_eq!(streams[0]["src"], serde_json::json!(item.playable_url));

    let wire = serde_json::to_string(item).expect("item serializes");
    assert!(!wire.contains(KEY), "key in stored item: {wire}");
    assert!(!wire.contains("ApiKey"), "query in stored item: {wire}");
    assert!(!item.source_url.contains(KEY));
}

/// Audio and subtitle tracks carry the key upstream: each minted
/// track keeps its place, and a track whose source is refused is dropped.
#[tokio::test]
async fn jellyfin_tracks_store_only_minted_sources() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let master =
        format!("https://cdn.example/Videos/abc/master.m3u8?MediaSourceId=abc&ApiKey={KEY}");
    let audio_src = format!(
        "https://cdn.example/Videos/abc/master.m3u8?MediaSourceId=abc&AudioStreamIndex=2&ApiKey={KEY}"
    );
    let refused_src =
        format!("http://10.0.0.5/Videos/abc/master.m3u8?AudioStreamIndex=9&ApiKey={KEY}");
    let subtitle =
        format!("https://cdn.example/Videos/abc/abc/Subtitles/3/Stream.vtt?ApiKey={KEY}");
    let mut state = seeded_state("https://cdn.example/web/#/details?id=abc", "", "resolving");
    let media = ResolvedMedia {
        audio_tracks: vec![
            AudioTrack {
                id: "2".to_owned(),
                label: "English".to_owned(),
                language: Some("en".to_owned()),
                is_default: true,
                auto_dubbed: false,
                src: Some(audio_src),
                streams: Vec::new(),
            },
            AudioTrack {
                id: "9".to_owned(),
                label: "Refused".to_owned(),
                language: None,
                is_default: false,
                auto_dubbed: false,
                src: Some(refused_src),
                streams: Vec::new(),
            },
        ],
        text_tracks: vec![TextTrack {
            id: "en-1".to_owned(),
            src: subtitle,
            label: "English".to_owned(),
            language: Some("en".to_owned()),
            kind: TrackKind::Subtitles,
            track_type: "vtt".to_owned(),
            is_default: true,
            fonts: Vec::new(),
            needs_mint: true,
        }],
        unavailable_text_tracks: vec!["Signs (PGS)".to_owned()],
        ..relay_media(&master)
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
    let audio = serde_json::to_value(&item.audio_tracks).expect("audio tracks");
    let audio = audio.as_array().expect("audio tracks");
    assert_eq!(audio.len(), 1, "the refused track is dropped");
    assert!(
        audio[0]["src"]
            .as_str()
            .unwrap_or_default()
            .starts_with("/api/media/proxy/")
    );
    let text = serde_json::to_value(&item.text_tracks).expect("text tracks");
    let text = text.as_array().expect("text tracks");
    assert!(
        text[0]["src"]
            .as_str()
            .unwrap_or_default()
            .starts_with("/api/media/proxy/")
    );
    assert_eq!(item.unavailable_text_tracks[0], "Signs (PGS)");
    let wire = serde_json::to_string(item).expect("item serializes");
    assert!(!wire.contains(KEY), "key in stored item: {wire}");
    assert!(!wire.contains("ApiKey"), "query in stored item: {wire}");
}

/// A track's own quality ladder is minted like the item's qualities: each
/// stream keeps its place as a proxy path, and no key reaches the stored item.
#[tokio::test]
async fn jellyfin_track_ladders_store_only_minted_sources() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let master =
        format!("https://cdn.example/Videos/abc/master.m3u8?MediaSourceId=abc&ApiKey={KEY}");
    let ladder_src = format!(
        "https://cdn.example/Videos/abc/master.m3u8?MediaSourceId=abc&AudioStreamIndex=2&MaxHeight=720&ApiKey={KEY}"
    );
    let mut state = seeded_state("https://cdn.example/web/#/details?id=abc", "", "resolving");
    let media = ResolvedMedia {
        audio_tracks: vec![AudioTrack {
            id: "2".to_owned(),
            label: "German".to_owned(),
            language: Some("de".to_owned()),
            is_default: false,
            auto_dubbed: false,
            src: Some(master.clone()),
            streams: vec![MediaStream {
                id: "h720".to_owned(),
                src: ladder_src,
                height: Some(720),
                label: "720p".to_owned(),
                codecs: None,
                adaptive: true,
            }],
        }],
        ..relay_media(&master)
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
    let audio = serde_json::to_value(&item.audio_tracks).expect("audio tracks");
    let stream = &audio[0]["streams"][0];
    assert_eq!(stream["id"], "h720");
    assert!(
        stream["src"]
            .as_str()
            .unwrap_or_default()
            .starts_with("/api/media/proxy/")
    );
    let wire = serde_json::to_string(item).expect("item serializes");
    assert!(!wire.contains(KEY), "key in stored item: {wire}");
    assert!(!wire.contains("ApiKey"), "query in stored item: {wire}");
}
