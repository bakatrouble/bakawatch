use bakawatch_media::resolve::ladder::*;

use bakawatch_media::ytdlp::FormatInfo;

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

#[test]
fn format_args_use_cap_in_format_and_sort() {
    let args = ytdlp_format_args("https://example.com/v", PLAYBACK_MAX_HEIGHT);
    let joined = args.join(" ");
    assert!(joined.contains("bestvideo*[height<=1080]+bestaudio/best[height<=1080]/best"));
    assert!(joined.contains("res:1080,codec:h264:vp9:av01,acodec:mp4a:opus,+size,+br"));
    assert!(joined.contains("--no-playlist"));
    assert!(args.last().unwrap().ends_with("/v"));
}

#[test]
fn ladder_caps_at_1080() {
    let formats = vec![
        format("h360", "https://cdn.example/360.mp4", Some(360)),
        format("h720", "https://cdn.example/720.mp4", Some(720)),
        format("h1080", "https://cdn.example/1080.mp4", Some(1080)),
        format("h1440", "https://cdn.example/1440.mp4", Some(1440)),
        format("h2160", "https://cdn.example/2160.mp4", Some(2160)),
    ];
    let selected = build_selectable(&formats, "https://cdn.example/720.mp4", 1080);
    let heights: Vec<Option<u32>> = selected.streams.iter().map(|s| s.height).collect();
    assert!(!heights.contains(&Some(1440)));
    assert!(
        selected
            .streams
            .iter()
            .all(|s| s.height.unwrap_or(0) <= 1080)
    );
    assert_eq!(selected.streams.len(), 3);
}

#[test]
fn split_av_formats_are_skipped_for_paired_hls() {
    let mut video_only = format("v", "https://cdn.example/v.m3u8", Some(720));
    video_only.audio_codec = Some("none".to_owned());
    let mut audio_only = format("a", "https://cdn.example/a.m3u8", None);
    audio_only.video_codec = Some("none".to_owned());
    let selected = build_selectable(&[video_only, audio_only], "", 1080);
    assert_eq!(
        selected.streams,
        [] as [bakawatch_schema::room::MediaStream; 0]
    );
}

#[test]
fn adaptive_manifest_becomes_auto_default() {
    let mut manifest = format("m", "https://cdn.example/master.m3u8", None);
    manifest.ext = "m3u8".to_owned();
    let progressive = format("p", "https://cdn.example/720.mp4", Some(720));
    let selected = build_selectable(
        &[progressive, manifest],
        "https://cdn.example/master.m3u8",
        1080,
    );
    assert_eq!(selected.default_id.as_deref(), Some("auto"));
    assert!(selected.streams.first().unwrap().adaptive);
}
