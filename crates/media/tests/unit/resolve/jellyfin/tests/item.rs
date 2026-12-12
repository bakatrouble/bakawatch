//! Single-item resolve against the fake Jellyfin server.

use super::*;

use bakawatch_media::model::ResolvedMedia;
use bakawatch_schema::shared::PlaybackMode;
use url::Url;

#[tokio::test]
async fn episode_resolves_to_a_relay_plan_with_no_key_in_source_url() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media: ResolvedMedia = (link(&server, EP)).resolve_link().await.expect("resolves");
    assert_eq!(media.title, "Show S01E02 – Pilot");
    assert_eq!(media.duration_secs, Some(1200));
    assert_eq!(media.playback_mode, PlaybackMode::Relay);
    assert_eq!(media.source_url, format!("{base}/web/#/details?id={EP}"));
    assert!(!media.source_url.contains(KEY));

    let master = Url::parse(&media.playable_url).expect("master url");
    assert_eq!(master.path(), format!("/Videos/{EP}/master.m3u8"));
    assert_eq!(param(&master, "MediaSourceId").as_deref(), Some(EP));
    assert_eq!(param(&master, "VideoCodec").as_deref(), Some("h264"));
    assert_eq!(param(&master, "AudioCodec").as_deref(), Some("aac"));
    assert_eq!(param(&master, "SegmentContainer").as_deref(), Some("ts"));
    assert_eq!(param(&master, "ApiKey").as_deref(), Some(KEY));
    let session = param(&master, "PlaySessionId").expect("PlaySessionId");
    assert_session_id_shape(&session);

    assert_eq!(media.streams.len(), 1);
    assert_eq!(media.streams[0].src, media.playable_url);
    let thumb = media.thumbnail_url.expect("primary image");
    assert!(thumb.starts_with(&format!("{base}/Items/{EP}/Images/Primary?")));
    assert!(thumb.contains(&format!("ApiKey={KEY}")));
}

#[tokio::test]
async fn item_tracks_come_from_the_first_media_source() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media = (link(&server, TRACKS))
        .resolve_link()
        .await
        .expect("resolves");
    let audio: Vec<(&str, bool)> = media
        .audio_tracks
        .iter()
        .map(|t| (t.id.as_str(), t.is_default))
        .collect();
    assert_eq!(audio, [("2", true), ("1", false)]);
    // The item plays the track the player shows first, not Jellyfin's own pick.
    let playing = Url::parse(&media.playable_url).expect("playable master");
    assert_eq!(param(&playing, "AudioStreamIndex").as_deref(), Some("2"));
    let first = media.audio_tracks[0].src.as_deref().expect("audio src");
    let url = Url::parse(first).expect("audio master");
    assert_eq!(param(&url, "AudioStreamIndex").as_deref(), Some("2"));
    assert_eq!(param(&url, "MediaSourceId").as_deref(), Some("src1"));
    assert_eq!(param(&url, "ApiKey").as_deref(), Some(KEY));

    // Each audio choice gets its own session. The playing master is the
    // first track's own master (same session, same transcode job), and each
    // session is stable across resolves.
    let session_of = |src: &str| {
        let url = Url::parse(src).expect("track url");
        param(&url, "PlaySessionId").expect("PlaySessionId")
    };
    let picked = session_of(first);
    let other = session_of(media.audio_tracks[1].src.as_deref().expect("second src"));
    let base = session_of(&media.playable_url);
    assert_session_id_shape(&picked);
    assert_ne!(picked, other, "different audio index, different session");
    assert_eq!(picked, base, "the playing master is the first track's job");
    let again = (link(&server, TRACKS))
        .resolve_link()
        .await
        .expect("resolves again");
    assert_eq!(
        session_of(again.audio_tracks[0].src.as_deref().expect("src")),
        picked,
        "same choice, same session on every resolve"
    );

    assert_eq!(media.text_tracks.len(), 1);
    let track = &media.text_tracks[0];
    assert!(track.needs_mint);
    assert!(track.is_default);
    let vtt = Url::parse(&track.src).expect("subtitle url");
    assert_eq!(
        vtt.path(),
        format!("/Videos/{TRACKS}/src1/Subtitles/3/Stream.vtt")
    );
    assert_eq!(param(&vtt, "ApiKey").as_deref(), Some(KEY));
    assert_eq!(media.unavailable_text_tracks, ["eng"]);
    assert!(!media.source_url.contains(KEY));
    assert!(!media.playable_url.is_empty());
}

#[tokio::test]
async fn multi_version_item_uses_its_first_media_source() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media = (link(&server, MULTI))
        .resolve_link()
        .await
        .expect("resolves");
    let master = Url::parse(&media.playable_url).expect("master url");
    assert_eq!(param(&master, "MediaSourceId").as_deref(), Some("v1"));
    assert_eq!(media.duration_secs, None, "zero ticks mean no duration");
    assert!(media.thumbnail_url.is_none(), "no primary image");
}

/// A `PlaySessionId` is 32 lowercase hex characters.
fn assert_session_id_shape(session: &str) {
    assert_eq!(session.len(), 32, "{session}");
    assert!(
        session
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "{session}"
    );
}

#[tokio::test]
async fn audio_item_master_carries_a_stable_play_session() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let first = (link(&server, SONG))
        .resolve_link()
        .await
        .expect("resolves");
    let url = Url::parse(&first.playable_url).expect("audio master");
    assert_eq!(url.path(), format!("/Audio/{SONG}/master.m3u8"));
    let session = param(&url, "PlaySessionId").expect("PlaySessionId");
    assert_session_id_shape(&session);
    let again = (link(&server, SONG))
        .resolve_link()
        .await
        .expect("resolves");
    assert_eq!(
        param(
            &Url::parse(&again.playable_url).expect("url"),
            "PlaySessionId"
        ),
        Some(session),
        "same item and source, same session"
    );
}

#[tokio::test]
async fn video_item_offers_the_source_then_lower_qualities() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media = (link(&server, QUALITY))
        .resolve_link()
        .await
        .expect("resolves");
    let ids: Vec<(&str, Option<u32>, &str)> = media
        .streams
        .iter()
        .map(|s| (s.id.as_str(), s.height, s.label.as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("default", Some(1080), "1080p"),
            ("h720", Some(720), "720p"),
            ("h480", Some(480), "480p"),
            ("h360", Some(360), "360p"),
        ]
    );
    assert_eq!(media.default_stream_id.as_deref(), Some("default"));
    assert_eq!(media.streams[0].src, media.playable_url);

    // Each lower quality is the same master with its own cap, bitrate and session,
    // and every one keeps the server key so the mint step can replace it.
    let source = Url::parse(&media.playable_url).expect("source master");
    assert_eq!(param(&source, "MaxHeight"), None);
    let mut sessions = vec![param(&source, "PlaySessionId").expect("session")];
    for stream in &media.streams[1..] {
        let url = Url::parse(&stream.src).expect("rendition master");
        assert_eq!(url.path(), format!("/Videos/{QUALITY}/master.m3u8"));
        assert_eq!(param(&url, "ApiKey").as_deref(), Some(KEY));
        let height = stream.height.expect("height").to_string();
        assert_eq!(param(&url, "MaxHeight").as_deref(), Some(height.as_str()));
        assert_eq!(param(&url, "AudioStreamIndex").as_deref(), Some("1"));
        let session = param(&url, "PlaySessionId").expect("session");
        assert!(!sessions.contains(&session), "each quality has its own job");
        sessions.push(session);
    }
    assert_eq!(
        param(
            &Url::parse(&media.streams[1].src).expect("720"),
            "VideoBitRate"
        )
        .as_deref(),
        Some("6000000")
    );
}

#[tokio::test]
async fn item_chapters_span_to_the_next_start_and_the_runtime() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media = (link(&server, QUALITY))
        .resolve_link()
        .await
        .expect("resolves");
    let spans: Vec<(u64, u64, &str)> = media
        .chapters
        .iter()
        .map(|c| (c.start_ms, c.end_ms, c.title.as_str()))
        .collect();
    assert_eq!(
        spans,
        [
            (0, 300_000, "Intro"),
            (300_000, 900_000, "Main"),
            (900_000, 1_200_000, "Credits"),
        ]
    );
}

#[tokio::test]
async fn item_without_a_video_height_offers_one_quality() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media = (link(&server, EP)).resolve_link().await.expect("resolves");
    assert_eq!(media.streams.len(), 1);
    assert_eq!(media.streams[0].height, None);
    assert!(media.chapters.is_empty());
}
