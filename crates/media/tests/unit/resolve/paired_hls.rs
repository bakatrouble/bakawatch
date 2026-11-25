use bakawatch_media::resolve::paired_hls::*;

use bakawatch_media::ytdlp::FormatInfo;

fn video_format(id: &str, height: u32) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}.m3u8")),
        ext: "mp4".to_owned(),
        height: Some(height),
        width: Some(height * 16 / 9),
        video_codec: Some("avc1.640028".to_owned()),
        audio_codec: Some("none".to_owned()),
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

fn audio_format(id: &str) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}.m3u8")),
        ext: "mp4".to_owned(),
        height: None,
        width: None,
        video_codec: Some("none".to_owned()),
        audio_codec: Some("mp4a.40.2".to_owned()),
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

#[test]
fn pairs_video_ladder_with_audio() {
    let formats = vec![
        video_format("v360", 360),
        video_format("v720", 720),
        audio_format("a"),
    ];
    let paired = pick_paired_hls(&formats, 1080, None).expect("pairs");
    assert_eq!(paired.videos.len(), 2);
    assert_eq!(paired.videos[0].height, 720);
    assert_eq!(paired.audios.len(), 1);
    assert_eq!(paired.audios[0].id, "a");
    assert!(paired.master_playlist.contains("#EXT-X-STREAM-INF"));
    assert!(paired.master_playlist.contains("GROUP-ID=\"audio\""));
}

#[test]
fn no_audio_means_no_pairing() {
    assert!(pick_paired_hls(&[video_format("v720", 720)], 1080, None).is_none());
}

#[test]
fn cap_applies_to_paired_rungs() {
    let formats = vec![
        video_format("v720", 720),
        video_format("v1440", 1440),
        audio_format("a"),
    ];
    let paired = pick_paired_hls(&formats, 1080, None).expect("pairs");
    assert!(paired.videos.iter().all(|v| v.height <= 1080));
}

#[test]
fn parses_fixture_master_playlist() {
    let bytes = include_bytes!("../../../tests/fixtures/youtube_paired_master.m3u8");
    let variants = parse_master_playlist(bytes).expect("fixture parses");
    assert_eq!(variants.len(), 3);
    let heights: Vec<Option<u64>> = variants.iter().map(|v| v.height).collect();
    assert!(heights.contains(&Some(360)));
    assert!(heights.contains(&Some(720)));
}

#[test]
fn rejects_media_playlist_as_master() {
    let media = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg.ts\n#EXT-X-ENDLIST\n";
    assert!(parse_master_playlist(media).is_err());
}
