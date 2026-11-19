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
        let ext = serde_json::to_value(f.download_info.ext)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("{:?}", f.download_info.ext));
        Self {
            format_id: f.format_id.clone(),
            url: f.download_info.url.clone(),
            ext,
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
