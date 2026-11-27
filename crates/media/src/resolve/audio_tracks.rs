//! Multi-language audio track list.
//!
//! YouTube multi-language videos list one audio rendition per language in
//! yt-dlp order (dubbed tracks usually precede the original), so the paired
//! HLS master needs every AAC rendition as an `EXT-X-MEDIA` alternate —
//! not just the default the player starts on. This module builds the
//! snapshot `audioTracks[]` wire list and the shared ordered rendition
//! picker the paired master consumes. Choice is per-viewer and local to
//! the player (hls.js audio-track switch); the room playback state
//! (play/pause/seek) never changes on an audio switch.
//!
//! Order follows the shared user rule ([`crate::resolve::track_order`]):
//! default first, other embedded tracks next, `dubbed-auto` tracks last.

use super::track_order::order_tracks;
use crate::ytdlp::FormatInfo;

use bakawatch_schema::room::AudioTrack;

/// Label cap, matching the caption track sanitizer's 64-char slice.
const MAX_LABEL_CHARS: usize = 64;

/// Ordered pairable audio renditions, one per language: yt-dlp order is
/// preserved for the default pick (first original wins, else first
/// pairable), duplicates keep the original over a dub and otherwise the
/// later (higher-quality itag) entry, then the shared
/// default-first/embedded-next/dubbed-last order applies.
#[must_use]
pub fn ordered_pairable_audio<'a>(
    formats: &'a [FormatInfo],
    video_language: Option<&str>,
) -> Vec<&'a FormatInfo> {
    let mut keys: Vec<String> = Vec::new();
    let mut picks: Vec<&'a FormatInfo> = Vec::new();
    for format in formats.iter().filter(|f| f.is_pairable_audio()) {
        let key = format.dedupe_key();
        if let Some(index) = keys.iter().position(|k| k == &key) {
            // Prefer the original; same-signal duplicates keep the
            // later (higher-quality itag) rendition.
            if format.is_original_audio(video_language)
                || !picks[index].is_original_audio(video_language)
            {
                picks[index] = format;
            }
        } else {
            keys.push(key);
            picks.push(format);
        }
    }
    let default_index = picks
        .iter()
        .position(|f| f.is_original_audio(video_language))
        .unwrap_or(0);
    order_tracks(
        picks,
        default_index,
        |f| f.is_dubbed_auto(),
        |f| {
            f.language
                .as_deref()
                .map_or_default(|l| l.trim().to_ascii_lowercase())
        },
    )
}

/// Build the snapshot `audioTracks[]` list (no count cap).
#[must_use]
pub fn build_audio_tracks(formats: &[FormatInfo], video_language: Option<&str>) -> Vec<AudioTrack> {
    ordered_pairable_audio(formats, video_language)
        .into_iter()
        .enumerate()
        .map(|(index, format)| AudioTrack {
            id: format.format_id.clone(),
            label: format.audio_label(),
            language: format
                .language
                .clone()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty()),
            is_default: index == 0,
            auto_dubbed: format.is_dubbed_auto(),
            src: None,
        })
        .collect()
}

impl FormatInfo {
    /// True when the note marks an auto-dubbed rendition (`"… - dubbed-auto"`).
    #[must_use]
    pub fn is_dubbed_auto(&self) -> bool {
        self.format_note
            .as_deref()
            .is_some_and(|note| note.to_ascii_lowercase().contains("dubbed-auto"))
    }
}

impl FormatInfo {
    /// True for a pairable HLS audio rendition: HLS URL safe to quote into the
    /// generated master, audio-only, AAC (YouTube itags 233/234 report no audio
    /// codec and count as AAC).
    #[must_use]
    pub fn is_pairable_audio(&self) -> bool {
        let Some(url) = self.url.as_deref() else {
            return false;
        };
        let hls =
            self.ext.eq_ignore_ascii_case("m3u8") || url.to_ascii_lowercase().contains(".m3u8");
        if !hls || url.bytes().any(|b| b == b'"' || b == b'\r' || b == b'\n') {
            return false;
        }
        let video_missing = self
            .video_codec
            .as_deref()
            .is_none_or(|v| v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("null"));
        if !video_missing {
            return false;
        }
        match self.audio_codec.as_deref() {
            None => true,
            Some(acodec) if acodec.to_ascii_lowercase().starts_with("mp4a") => true,
            _ => false,
        }
    }
}

impl FormatInfo {
    /// Display label: the note prefix before `" - "` (`"العربية - dubbed-auto"`
    /// → `"العربية"`), else the full note, else the language tag.
    fn audio_label(&self) -> String {
        let raw = self
            .format_note
            .as_deref()
            .map(|note| note.split(" - ").next().unwrap_or_default().trim())
            .filter(|s| !s.is_empty())
            .or(self.language.as_deref())
            .unwrap_or("Audio");
        raw.chars().take(MAX_LABEL_CHARS).collect()
    }
}

impl FormatInfo {
    /// Dedupe key: lowercased language tag, else the format id (kept whole).
    fn dedupe_key(&self) -> String {
        self.language
            .as_deref()
            .map(|l| l.trim().to_ascii_lowercase())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| self.format_id.clone())
    }
}
