//! yt-dlp format metadata (SYNC-153 carrier).
//!
//! [`FormatInfo`] is the ladder/pairing input: container, codecs, and — for
//! the original-language audio rule — the `language` tag, `format_note`,
//! and default flag. The Rust yt-dlp crate exposes no default-audio field,
//! so live extracts report `false` and the language/note signals decide.

/// One rung of the selectable-format ladder (T19 consumes these).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatInfo {
    /// yt-dlp `format_id` (e.g. `"303"`).
    pub format_id: String,
    /// Direct stream URL, when the extractor exposed one.
    pub url: Option<String>,
    /// Container extension as reported by yt-dlp (e.g. `"mp4"`).
    pub ext: String,
    /// Frame height in px, when known. Ladder selection keys off this.
    pub height: Option<u32>,
    /// Frame width in px, when known.
    pub width: Option<u32>,
    /// Video codec string (e.g. `"avc1.640028"`), when present.
    pub video_codec: Option<String>,
    /// Audio codec string, when present.
    pub audio_codec: Option<String>,
    /// Exact byte size, else the approximate size, else `None`.
    pub filesize: Option<i64>,
    /// Audio language tag reported by yt-dlp (e.g. `"en-US"`), when present.
    /// Dubbed YouTube tracks carry their own tag (`"ar"`, `"bn"`, …).
    pub language: Option<String>,
    /// yt-dlp `format_note` (e.g. `"American English - original (original)"`
    /// or `"العربية - dubbed-auto"`), when present.
    pub format_note: Option<String>,
    /// Whether the track is marked as the default audio rendition.
    pub audio_is_default: bool,
}

impl From<&yt_dlp::model::format::Format> for FormatInfo {
    fn from(f: &yt_dlp::model::format::Format) -> Self {
        Self {
            format_id: f.format_id.clone(),
            url: f.download_info.url.clone(),
            ext: extension_label(f.download_info.ext),
            height: f.video_resolution.height,
            width: f.video_resolution.width,
            video_codec: f.codec_info.video_codec.clone(),
            audio_codec: f.codec_info.audio_codec.clone(),
            filesize: f.file_info.filesize.or(f.file_info.filesize_approx),
            language: f.language.clone(),
            format_note: f.format_note.clone(),
            audio_is_default: false,
        }
    }
}

/// yt-dlp `ext` as the ladder sees it, matched on the already-typed
/// [`yt_dlp::model::format::Extension`] from the yt-dlp struct — no
/// `serde_json::Value` round-trip. Spellings are the yt-dlp serde strings
/// (`"mp4"`, `"m4a"`, `"none"`, `"unknown"`), so the persisted format is
/// unchanged.
fn extension_label(ext: yt_dlp::model::format::Extension) -> String {
    use yt_dlp::model::format::Extension as E;
    match ext {
        E::M4A => "m4a",
        E::Mp3 => "mp3",
        E::Mp4 => "mp4",
        E::Webm => "webm",
        E::Flac => "flac",
        E::Ogg => "ogg",
        E::Wav => "wav",
        E::Aac => "aac",
        E::Aiff => "aiff",
        E::Avi => "avi",
        E::Ts => "ts",
        E::Flv => "flv",
        E::Mhtml => "mhtml",
        E::None => "none",
        E::Unknown => "unknown",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format_with_ext(ext: yt_dlp::model::format::Extension) -> yt_dlp::model::format::Format {
        serde_json::from_value(serde_json::json!({
            "format": "test",
            "format_id": "x",
            "ext": match ext {
                yt_dlp::model::format::Extension::Unknown => "some-future-ext".to_owned(),
                _ => extension_label(ext),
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
    fn ext_malformed_spellings_fall_back_without_changing_shape() {
        // `None` keeps the `"none"` spelling (not a placeholder); an
        // unrecognized yt-dlp `ext` deserializes to `Unknown` and keeps the
        // `"unknown"` spelling, so the persisted `FormatInfo.ext` shape is
        // unchanged by the typed read.
        assert_eq!(
            FormatInfo::from(&format_with_ext(yt_dlp::model::format::Extension::None)).ext,
            "none"
        );
        assert_eq!(
            FormatInfo::from(&format_with_ext(yt_dlp::model::format::Extension::Unknown)).ext,
            "unknown"
        );
    }
}
