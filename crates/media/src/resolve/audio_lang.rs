//! Original-language audio preference.
//!
//! YouTube multi-language videos list one audio rendition per language, and
//! yt-dlp order puts the first dubbed track ahead of the original, so a
//! first-track-wins pick lands on e.g. the Arabic dub instead of the
//! English original. The rule below is pure and unit-testable: the paired
//! HLS picker and any later audio choice share it, keeping the Fake and
//! Live extractor paths consistent (both flow through the resolver).

use crate::ytdlp::FormatInfo;

fn languages_match(left: &str, right: &str) -> bool {
    left.trim().eq_ignore_ascii_case(right.trim())
}

impl FormatInfo {
    /// True when `format` is the video's original-language audio.
    /// `video_language` is the extract's top-level language (`Video::language`,
    /// e.g. `"en-US"`). A track counts as original when it is flagged default,
    /// its note says `original`, or its language tag equals the video language.
    #[must_use]
    pub fn is_original_audio(&self, video_language: Option<&str>) -> bool {
        if self.audio_is_default {
            return true;
        }
        if self.note_marks_original() {
            return true;
        }
        matches!(
            (self.language.as_deref(), video_language),
            (Some(track), Some(video)) if languages_match(track, video)
        )
    }
}

impl FormatInfo {
    /// True when the note marks an original-language rendition: it contains
    /// `original` (e.g. `"American English - original (original)"` or
    /// `"English (US) original (default), medium"`). Dubbed tracks use the
    /// `"… - dubbed-auto"` shape, which never contains that word.
    fn note_marks_original(&self) -> bool {
        self.format_note
            .as_deref()
            .is_some_and(|note| note.to_ascii_lowercase().contains("original"))
    }
}
