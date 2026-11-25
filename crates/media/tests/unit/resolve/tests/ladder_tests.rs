// Ladder regression tests: single-track HLS is never Auto.
//
// The Rust yt-dlp crate normalizes explicit `none` codecs to `None`, so
// these tests use both spellings: the literal marker (homelab parity) and
// the crate's absent-codec shapes (itag 233/270).

use super::*;
use bakawatch_media::resolve::ladder::build_selectable;

fn format(id: &str, url: &str, height: Option<u32>) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(url.to_owned()),
        ext: "mp4".to_owned(),
        height,
        width: None,
        video_codec: Some("avc1.640028".to_owned()),
        audio_codec: Some("mp4a.40.2".to_owned()),
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

/// One HLS media-playlist format, crate spelling: the Rust yt-dlp crate
/// normalizes explicit `none` codecs to `None` on deserialize.
fn hls_format(
    id: &str,
    url: &str,
    ext: &str,
    height: Option<u32>,
    vcodec: Option<&str>,
    acodec: Option<&str>,
) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(url.to_owned()),
        ext: ext.to_owned(),
        height,
        width: height.map(|h| h * 16 / 9),
        video_codec: vcodec.map(str::to_owned),
        audio_codec: acodec.map(str::to_owned),
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

#[test]
fn audio_only_hls_never_becomes_auto() {
    // Explicit-`none` spelling (homelab cc8f09a parity): the audio-only
    // manifest loses to the real master.
    let audio_only = hls_format(
        "a",
        "https://cdn.example/audio.m3u8",
        "mp4",
        None,
        Some("none"),
        Some("mp4a.40.2"),
    );
    let master = hls_format(
        "m",
        "https://cdn.example/master.m3u8",
        "m3u8",
        None,
        None,
        None,
    );
    let selected = build_selectable(
        &[audio_only, master],
        "https://cdn.example/master.m3u8",
        1080,
    );
    assert_eq!(selected.playable_url, "https://cdn.example/master.m3u8");
    assert!(
        selected
            .streams
            .iter()
            .all(|s| s.src != "https://cdn.example/audio.m3u8")
    );
}

#[test]
fn crate_style_audio_only_hls_is_not_playable() {
    // YouTube itag 233 shape through the yt-dlp crate: ext mp4, `.m3u8`
    // URL, both codecs absent. Must not become Auto next to progressive.
    let audio_only = hls_format(
        "a233",
        "https://cdn.example/a233/playlist/index.m3u8",
        "mp4",
        None,
        None,
        None,
    );
    let progressive = format("p", "https://cdn.example/360.mp4", Some(360));
    let selected = build_selectable(
        &[audio_only, progressive],
        "https://cdn.example/360.mp4",
        1080,
    );
    assert_eq!(selected.playable_url, "https://cdn.example/360.mp4");
    assert!(selected.streams.iter().all(|s| !s.adaptive));
}

#[test]
fn crate_style_video_only_hls_is_not_auto() {
    // YouTube itag 270 shape: H.264 video, no audio codec, ext mp4.
    let video_only = hls_format(
        "v270",
        "https://cdn.example/v270/playlist/index.m3u8",
        "mp4",
        Some(1080),
        Some("avc1.640028"),
        None,
    );
    let progressive = format("p", "https://cdn.example/360.mp4", Some(360));
    let selected = build_selectable(
        &[video_only, progressive],
        "https://cdn.example/360.mp4",
        1080,
    );
    assert_eq!(selected.playable_url, "https://cdn.example/360.mp4");
    assert!(
        selected
            .streams
            .iter()
            .all(|s| !s.src.contains("playlist/index.m3u8"))
    );
}

#[test]
fn true_master_without_codecs_stays_auto() {
    // A real master manifest reports no codecs with ext m3u8: still Auto.
    let master = hls_format(
        "m",
        "https://cdn.example/master.m3u8",
        "m3u8",
        None,
        None,
        None,
    );
    let selected = build_selectable(
        std::slice::from_ref(&master),
        "https://cdn.example/master.m3u8",
        1080,
    );
    assert_eq!(selected.default_id.as_deref(), Some("auto"));
    assert!(selected.streams.first().unwrap().adaptive);
}

#[test]
fn muxed_progressive_with_omitted_acodec_stays() {
    // ARD-style: yt-dlp omits `acodec` on muxed progressive MP4s, which
    // stay playable (only manifest-shaped formats face the missing-codec
    // guard, so non-YouTube progressive behaviour is unchanged).
    let mut muxed = format("p", "https://cdn.example/720.mp4", Some(720));
    muxed.audio_codec = None;
    let selected = build_selectable(
        std::slice::from_ref(&muxed),
        "https://cdn.example/720.mp4",
        1080,
    );
    assert_eq!(selected.playable_url, "https://cdn.example/720.mp4");
    assert_eq!(selected.streams.len(), 1);
}
