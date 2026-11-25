use bakawatch_media::ytdlp::format_info::*;

fn format_with_ext(ext: yt_dlp::model::format::Extension) -> yt_dlp::model::format::Format {
    serde_json::from_value(serde_json::json!({
        "format": "test",
        "format_id": "x",
        "ext": match ext {
            yt_dlp::model::format::Extension::Unknown => serde_json::Value::from("some-future-ext"),
            _ => serde_json::to_value(ext).expect("extension serializes"),
        },
        "url": "https://cdn.example/x.mp4",
        "http_headers": {},
    }))
    .expect("fixture format parses")
}

#[test]
fn ext_uses_typed_yt_dlp_spelling() {
    // Known extensions keep their yt-dlp serde spelling.
    for (ext, want) in [
        (yt_dlp::model::format::Extension::M4A, "m4a"),
        (yt_dlp::model::format::Extension::Mp3, "mp3"),
        (yt_dlp::model::format::Extension::Mp4, "mp4"),
        (yt_dlp::model::format::Extension::Webm, "webm"),
        (yt_dlp::model::format::Extension::Ogg, "ogg"),
        (yt_dlp::model::format::Extension::Ts, "ts"),
    ] {
        assert_eq!(FormatInfo::from(&format_with_ext(ext)).ext, want);
    }
}

#[test]
fn ext_none_and_unknown_fall_back_to_bin() {
    // `None` and `Unknown` have no real extension; `Extension::as_str`
    // gives both `"bin"`.
    assert_eq!(
        FormatInfo::from(&format_with_ext(yt_dlp::model::format::Extension::None)).ext,
        "bin"
    );
    assert_eq!(
        FormatInfo::from(&format_with_ext(yt_dlp::model::format::Extension::Unknown)).ext,
        "bin"
    );
}
