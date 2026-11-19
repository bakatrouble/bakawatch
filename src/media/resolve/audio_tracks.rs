//! Multi-language audio track list (SYNC-154).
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
//! Order follows the shared user rule ([`crate::media::resolve::track_order`]):
//! default first, other embedded tracks next, `dubbed-auto` tracks last.

use serde::Serialize;

use super::audio_lang::is_original_audio;
use super::track_order::order_tracks;
use crate::media::ytdlp::FormatInfo;

/// Label cap, matching the caption track sanitizer's 64-char slice.
const MAX_LABEL_CHARS: usize = 64;

/// One playlist audio track. `serde` is camelCase for later wire use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrack {
    /// yt-dlp `format_id` of the chosen rendition for this language.
    pub id: String,
    /// Display label (note prefix or language, ≤64 chars).
    pub label: String,
    /// BCP-47 language tag, when reported.
    pub language: Option<String>,
    /// True for the default (original-language, else first) track.
    pub is_default: bool,
    /// True when the note marks an auto-dubbed rendition.
    pub auto_dubbed: bool,
}

/// True when the note marks an auto-dubbed rendition (`"… - dubbed-auto"`).
#[must_use]
pub fn is_dubbed_auto(format: &FormatInfo) -> bool {
    format
        .format_note
        .as_deref()
        .is_some_and(|note| note.to_ascii_lowercase().contains("dubbed-auto"))
}

/// True for a pairable HLS audio rendition: HLS URL safe to quote into the
/// generated master, audio-only, AAC (YouTube itags 233/234 report no audio
/// codec and count as AAC).
#[must_use]
pub fn is_pairable_audio(format: &FormatInfo) -> bool {
    let Some(url) = format.url.as_deref() else {
        return false;
    };
    let hls = format.ext.eq_ignore_ascii_case("m3u8") || url.to_ascii_lowercase().contains(".m3u8");
    if !hls || url.bytes().any(|b| b == b'"' || b == b'\r' || b == b'\n') {
        return false;
    }
    let video_missing = format
        .video_codec
        .as_deref()
        .is_none_or(|v| v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("null"));
    if !video_missing {
        return false;
    }
    match format.audio_codec.as_deref() {
        None => true,
        Some(acodec) if acodec.to_ascii_lowercase().starts_with("mp4a") => true,
        _ => false,
    }
}

/// Display label: the note prefix before `" - "` (`"العربية - dubbed-auto"`
/// → `"العربية"`), else the full note, else the language tag.
fn audio_label(format: &FormatInfo) -> String {
    let raw = format
        .format_note
        .as_deref()
        .map(|note| note.split(" - ").next().unwrap_or_default().trim())
        .filter(|s| !s.is_empty())
        .or(format.language.as_deref())
        .unwrap_or("Audio");
    raw.chars().take(MAX_LABEL_CHARS).collect()
}

/// Dedupe key: lowercased language tag, else the format id (kept whole).
fn dedupe_key(format: &FormatInfo) -> String {
    format
        .language
        .as_deref()
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| format.format_id.clone())
}

/// Ordered pairable audio renditions, one per language: yt-dlp order is
/// preserved for the default pick (first original wins, else first
/// pairable), duplicates keep the original over a dub and otherwise the
/// later (higher-quality itag) entry, then the shared
/// default-first/embedded-next/dubbed-last order applies.
pub fn ordered_pairable_audio<'a>(
    formats: &'a [FormatInfo],
    video_language: Option<&str>,
) -> Vec<&'a FormatInfo> {
    let mut keys: Vec<String> = Vec::new();
    let mut picks: Vec<&'a FormatInfo> = Vec::new();
    for format in formats.iter().filter(|f| is_pairable_audio(f)) {
        let key = dedupe_key(format);
        match keys.iter().position(|k| k == &key) {
            Some(index) => {
                // Prefer the original; same-signal duplicates keep the
                // later (higher-quality itag) rendition.
                if is_original_audio(format, video_language)
                    || !is_original_audio(picks[index], video_language)
                {
                    picks[index] = format;
                }
            }
            None => {
                keys.push(key);
                picks.push(format);
            }
        }
    }
    let default_index = picks
        .iter()
        .position(|f| is_original_audio(f, video_language))
        .unwrap_or(0);
    order_tracks(
        picks,
        default_index,
        |f| is_dubbed_auto(f),
        |f| {
            f.language
                .as_deref()
                .map(|l| l.trim().to_ascii_lowercase())
                .unwrap_or_default()
        },
    )
}

/// Build the snapshot `audioTracks[]` list (no count cap).
pub fn build_audio_tracks(formats: &[FormatInfo], video_language: Option<&str>) -> Vec<AudioTrack> {
    ordered_pairable_audio(formats, video_language)
        .into_iter()
        .enumerate()
        .map(|(index, format)| AudioTrack {
            id: format.format_id.clone(),
            label: audio_label(format),
            language: format
                .language
                .clone()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty()),
            is_default: index == 0,
            auto_dubbed: is_dubbed_auto(format),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
