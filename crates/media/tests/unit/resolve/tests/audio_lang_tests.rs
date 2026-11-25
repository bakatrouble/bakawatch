// The paired audio choice prefers the video's original language
// over auto-dubbed tracks (YouTube D4slpOsnXPY ships 20+ dubbed renditions).

use super::*;
use bakawatch_media::resolve::audio_lang as audio_lang_mod;

/// Audio-only HLS rendition in the Rust yt-dlp crate spelling (both codecs
/// absent means an AAC rendition, e.g. YouTube itag 233/234).
fn hls_audio(
    id: &str,
    language: Option<&str>,
    format_note: Option<&str>,
    audio_is_default: bool,
) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}/index.m3u8")),
        ext: "mp4".to_owned(),
        height: None,
        width: None,
        video_codec: None,
        audio_codec: None,
        filesize: None,
        language: language.map(str::to_owned),
        format_note: format_note.map(str::to_owned),
        audio_is_default,
    }
}

fn hls_video(id: &str, height: u32) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}/index.m3u8")),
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

/// Trimmed real extract (`tests/fixtures/youtube_dubbed_audio.json`, from
/// `https://www.youtube.com/watch?v=D4slpOsnXPY`): the Arabic dubbed track
/// (233-0) sorts before the English original (233-19). The picker must
/// still choose the original.
#[test]
fn real_extract_prefers_english_original_audio() {
    let raw = include_str!("../../../../tests/fixtures/youtube_dubbed_audio.json");
    let parsed: serde_json::Value = serde_json::from_str(raw).expect("fixture parses");
    let video_language = parsed["language"].as_str();
    assert_eq!(video_language, Some("en-US"));
    let formats: Vec<FormatInfo> = parsed["formats"]
        .as_array()
        .expect("fixture has formats")
        .iter()
        .map(|entry| {
            let format: yt_dlp::model::format::Format =
                serde_json::from_value(entry.clone()).expect("format parses");
            FormatInfo::from(&format)
        })
        .collect();
    // The fixture preserves yt-dlp order: dubbed first, as the bug saw it.
    assert_eq!(formats[0].format_id, "233-0");
    assert_eq!(formats[0].language.as_deref(), Some("ar"));

    let paired =
        bakawatch_media::resolve::paired_hls::pick_paired_hls(&formats, 1080, video_language)
            .expect("pairs");
    assert_ne!(paired.audios[0].id, "233-0", "dubbed track must not win");
    assert!(
        paired.audios[0].id.ends_with("-19"),
        "original itag family, got {}",
        paired.audios[0].id
    );
    let chosen = formats
        .iter()
        .find(|f| f.format_id == paired.audios[0].id)
        .expect("chosen audio is a listed format");
    assert_eq!(chosen.language.as_deref(), Some("en-US"));
    assert!(
        chosen
            .format_note
            .as_deref()
            .is_some_and(|note| note.contains("original")),
        "chosen note: {:?}",
        chosen.format_note
    );
    assert!(audio_lang_mod::is_original_audio(chosen, video_language));
}

/// No language data anywhere: keep the previous first-track-wins behaviour.
#[test]
fn falls_back_to_first_track_without_language_data() {
    assert!(!audio_lang_mod::is_original_audio(
        &hls_audio("a", None, None, false),
        None
    ));
    let formats = vec![
        hls_video("v720", 720),
        hls_audio("a-first", None, None, false),
        hls_audio("a-second", None, None, false),
    ];
    let paired =
        bakawatch_media::resolve::paired_hls::pick_paired_hls(&formats, 1080, None).expect("pairs");
    assert_eq!(paired.audios[0].id, "a-first");
}

/// The original wins even when yt-dlp lists a dubbed track first.
#[test]
fn original_track_wins_even_when_not_first() {
    let dubbed = hls_audio("a-dubbed", Some("ar"), Some("العربية - dubbed-auto"), false);
    let original = hls_audio(
        "a-original",
        Some("en-US"),
        Some("American English - original (original)"),
        false,
    );
    assert!(!audio_lang_mod::is_original_audio(&dubbed, Some("en-US")));
    assert!(audio_lang_mod::is_original_audio(&original, Some("en-US")));
    let formats = vec![hls_video("v720", 720), dubbed, original];
    let paired =
        bakawatch_media::resolve::paired_hls::pick_paired_hls(&formats, 1080, Some("en-US"))
            .expect("pairs");
    assert_eq!(paired.audios[0].id, "a-original");
}

/// A `dubbed-auto` track never beats an original, whichever signal marks the
/// original: the language tag alone or the default flag alone.
#[test]
fn dubbed_auto_never_wins_over_original() {
    // Original visible only through the language tag (note has no
    // "original" marker).
    let by_language = vec![
        hls_video("v720", 720),
        hls_audio("a-dubbed", Some("ar"), Some("ar - dubbed-auto"), false),
        hls_audio("a-original", Some("en-US"), Some("English, medium"), false),
    ];
    let paired =
        bakawatch_media::resolve::paired_hls::pick_paired_hls(&by_language, 1080, Some("en-US"))
            .expect("pairs");
    assert_eq!(paired.audios[0].id, "a-original");

    // Original visible only through the default flag.
    let by_default = vec![
        hls_video("v720", 720),
        hls_audio("a-dubbed", None, Some("de-DE - dubbed-auto"), false),
        hls_audio("a-original", None, Some("Audio, medium"), true),
    ];
    let paired =
        bakawatch_media::resolve::paired_hls::pick_paired_hls(&by_default, 1080, Some("en-US"))
            .expect("pairs");
    assert_eq!(paired.audios[0].id, "a-original");
}

/// End to end through the shared resolver: the Fake extractor reports the
/// video language, and the paired master uses the original audio.
#[tokio::test]
async fn pipeline_prefers_original_paired_audio() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (mut extractor, _, _) = FakeExtractor::ok_with_args(vec![
        hls_video("v720", 720),
        hls_audio("a-dubbed", Some("ar"), Some("ar - dubbed-auto"), false),
        hls_audio(
            "a-original",
            Some("en-US"),
            Some("American English - original (original)"),
            false,
        ),
    ]);
    extractor.language = Some("en-US".to_owned());
    // Unreachable CORS proves the paired relay path skips the browser probe.
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Unreachable,
    });
    let resolved = resolve_media_source(input(
        "https://www.youtube.com/watch?v=D4slpOsnXPY",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("split AV resolves");
    let paired = resolved.paired_hls.as_ref().expect("paired master");
    assert_eq!(paired.audios[0].id, "a-original");
}
