use bakawatch_media::resolve::audio_tracks::*;

use bakawatch_media::ytdlp::FormatInfo;

fn hls_audio(id: &str, language: Option<&str>, note: Option<&str>) -> FormatInfo {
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
        format_note: note.map(str::to_owned),
        audio_is_default: false,
    }
}

fn dubbed(id: &str, lang: &str) -> FormatInfo {
    hls_audio(id, Some(lang), Some(&format!("{lang} - dubbed-auto")))
}

fn original(id: &str, lang: &str) -> FormatInfo {
    hls_audio(
        id,
        Some(lang),
        Some("American English - original (original)"),
    )
}

#[test]
fn default_first_embedded_next_dubbed_last() {
    let formats = vec![
        dubbed("a-ar", "ar"),
        original("a-en", "en-US"),
        dubbed("a-bn", "bn"),
    ];
    let tracks = build_audio_tracks(&formats, Some("en-US"));
    let langs: Vec<_> = tracks
        .iter()
        .map(|t| t.language.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(langs, vec!["en-US", "ar", "bn"]);
    assert!(tracks[0].is_default);
    assert!(!tracks[0].auto_dubbed);
    assert!(tracks[1..].iter().all(|t| t.auto_dubbed));
    assert_eq!(tracks.iter().filter(|t| t.is_default).count(), 1);
}

#[test]
fn same_language_dupes_keep_original_then_higher_itag() {
    let formats = vec![
        dubbed("233-0", "ar"),
        hls_audio("234-0", Some("ar"), Some("ar - dubbed-auto")),
        original("233-19", "en-US"),
        hls_audio(
            "234-19",
            Some("en-US"),
            Some("American English - original (original)"),
        ),
    ];
    let tracks = build_audio_tracks(&formats, Some("en-US"));
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].id, "234-19");
    assert_eq!(tracks[1].id, "234-0");
}

#[test]
fn falls_back_to_first_without_language_data() {
    let formats = vec![
        hls_audio("a-first", None, None),
        hls_audio("a-second", None, None),
    ];
    let tracks = build_audio_tracks(&formats, None);
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].id, "a-first");
    assert!(tracks[0].is_default);
}

#[test]
fn keeps_every_track_without_a_cap() {
    let many: Vec<FormatInfo> = (0..60)
        .map(|i| hls_audio(&format!("a{i:02}"), Some(&format!("lx{i:02}")), None))
        .collect();
    assert_eq!(build_audio_tracks(&many, None).len(), 60);
}

#[test]
fn wire_shape_carries_label_language_default() {
    let tracks = build_audio_tracks(&[original("a-en", "en-US")], Some("en-US"));
    let value = serde_json::to_value(&tracks).expect("serializes");
    assert_eq!(value[0]["id"], "a-en");
    assert_eq!(value[0]["label"], "American English");
    assert_eq!(value[0]["language"], "en-US");
    assert_eq!(value[0]["isDefault"], true);
}
