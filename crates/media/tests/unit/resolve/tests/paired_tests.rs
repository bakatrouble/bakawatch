// Paired-HLS regression tests: crate codec shapes and master body.

use super::*;
use bakawatch_media::resolve::paired_hls::{
    PairedAudio, PairedVideo, build_paired_master, pick_paired_hls,
};

/// Crate spellings: explicit `none` codecs arrive as `None` through the
/// Rust yt-dlp crate (YouTube itag 270/233 shapes: ext mp4, `.m3u8` URL).
fn crate_video_format(id: &str, height: u32) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}/playlist/index.m3u8")),
        ext: "mp4".to_owned(),
        height: Some(height),
        width: Some(height * 16 / 9),
        video_codec: Some("avc1.640028".to_owned()),
        audio_codec: None,
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

fn crate_audio_format(id: &str) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}/playlist/index.m3u8")),
        ext: "mp4".to_owned(),
        height: None,
        width: None,
        video_codec: None,
        audio_codec: None,
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

#[test]
fn pairs_crate_style_split_av() {
    let formats = vec![
        crate_video_format("v1080", 1080),
        crate_video_format("v144", 144),
        crate_audio_format("a233"),
    ];
    let paired = pick_paired_hls(&formats, 1080, None).expect("pairs");
    assert_eq!(
        paired.videos.iter().map(|v| v.height).collect::<Vec<_>>(),
        vec![1080, 144]
    );
    assert_eq!(paired.audios[0].id, "a233");
    assert_eq!(paired.audios[0].codec, "mp4a.40.2");
}

#[test]
fn master_pairs_each_rung_with_real_codecs() {
    let paired = pick_paired_hls(
        &[
            crate_video_format("v1080", 1080),
            crate_video_format("v144", 144),
            crate_audio_format("a233"),
        ],
        1080,
        None,
    )
    .expect("pairs");
    let body = &paired.master_playlist;
    assert!(body.starts_with("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-INDEPENDENT-SEGMENTS\n"));
    assert!(body.contains("AUDIO=\"audio\""));
    // The audio codec rides along per variant; no bare `"audio"` codec
    // entry (asserted absent below).
    assert!(body.contains("CODECS=\"avc1.640028,mp4a.40.2\""));
    assert!(!body.contains(",\"audio\""));
    assert_eq!(body.matches("#EXT-X-STREAM-INF").count(), 2);
}

#[test]
fn master_omits_resolution_without_width() {
    let audio = PairedAudio {
        id: "a".to_owned(),
        src: "https://cdn.example/a.m3u8".to_owned(),
        codec: "mp4a.40.2".to_owned(),
        language: Some("en".to_owned()),
        label: "English".to_owned(),
    };
    let with_width = PairedVideo {
        id: "v".to_owned(),
        src: "https://cdn.example/v.m3u8".to_owned(),
        height: 720,
        width: Some(1280),
        bandwidth: 1,
        codec: "avc1.64001F".to_owned(),
    };
    let without_width = PairedVideo {
        width: None,
        ..with_width.clone()
    };
    assert!(
        build_paired_master(&[with_width], std::slice::from_ref(&audio))
            .contains("RESOLUTION=1280x720")
    );
    assert!(
        !build_paired_master(&[without_width], std::slice::from_ref(&audio)).contains("RESOLUTION")
    );
}

#[test]
fn rejects_unsuitable_tracks() {
    // VP9 video rung, opus audio, and a quotable URL never pair.
    let vp9 = FormatInfo {
        video_codec: Some("vp09.00.40.08".to_owned()),
        ..crate_video_format("v625", 1080)
    };
    let opus = FormatInfo {
        audio_codec: Some("opus".to_owned()),
        ..crate_audio_format("a251")
    };
    let quoted = FormatInfo {
        url: Some("https://cdn.example/v720.m3u8?x=\"y".to_owned()),
        ..crate_video_format("v720", 720)
    };
    assert!(pick_paired_hls(&[vp9, crate_audio_format("a")], 1080, None).is_none());
    assert!(pick_paired_hls(&[crate_video_format("v720", 720), opus], 1080, None).is_none());
    assert!(pick_paired_hls(&[quoted, crate_audio_format("a")], 1080, None).is_none());
}
