//! Chapter list for a resolved item.
//!
//! The extractor's chapters (`start_time`/`end_time` in seconds) become
//! millisecond spans on the item timeline: malformed spans are dropped, the
//! rest are sorted by start, clamped to the known duration, and each one ends
//! where the next begins. A list with fewer than two chapters is no chapter
//! list at all, so the seekbar stays as it is for it.

use std::time::Duration;

use bakawatch_schema::room::PlaylistChapter;
use yt_dlp::model::chapter::Chapter;

/// One chapter before normalisation: start and end in seconds on the item timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct RawChapter {
    /// Chapter start (seconds).
    pub start_secs: f64,
    /// Chapter end (seconds); a span that does not end after its start is dropped.
    pub end_secs: f64,
    /// Chapter title; empty when the source has none.
    pub title: String,
}

/// Chapter spans for an extractor's chapters, or an empty list when fewer than two survive.
#[must_use]
pub fn build_chapters(raw: &[Chapter], duration_secs: Option<u64>) -> Vec<PlaylistChapter> {
    let raw: Vec<RawChapter> = raw
        .iter()
        .map(|chapter| RawChapter {
            start_secs: chapter.start_time,
            end_secs: chapter.end_time,
            title: chapter.title.clone().unwrap_or_default(),
        })
        .collect();
    normalize_chapters(&raw, duration_secs)
}

/// Chapter spans from raw seconds-based chapters: malformed spans dropped, the rest sorted,
/// clamped to the duration and made contiguous; empty when fewer than two survive.
#[must_use]
pub fn normalize_chapters(raw: &[RawChapter], duration_secs: Option<u64>) -> Vec<PlaylistChapter> {
    let limit_ms = duration_secs.and_then(|secs| secs.checked_mul(1000));
    let mut spans: Vec<PlaylistChapter> = raw
        .iter()
        .filter_map(|chapter| span(chapter, limit_ms))
        .collect();
    spans.sort_by_key(|chapter| chapter.start_ms);

    for index in 1..spans.len() {
        let next_start = spans[index].start_ms;
        let previous = &mut spans[index - 1];
        previous.end_ms = previous.end_ms.min(next_start);
    }
    spans.retain(|chapter| chapter.end_ms > chapter.start_ms);

    if spans.len() < 2 {
        return Vec::new();
    }
    spans
}

/// One extractor chapter as a millisecond span, or `None` when it is
/// malformed (non-finite, negative, empty, or starting past the duration).
fn span(chapter: &RawChapter, limit_ms: Option<u64>) -> Option<PlaylistChapter> {
    let start_ms = seconds_to_ms(chapter.start_secs)?;
    let mut end_ms = seconds_to_ms(chapter.end_secs)?;
    if let Some(limit) = limit_ms {
        if start_ms >= limit {
            return None;
        }
        end_ms = end_ms.min(limit);
    }
    if end_ms <= start_ms {
        return None;
    }
    Some(PlaylistChapter {
        start_ms,
        end_ms,
        title: chapter.title.trim().to_owned(),
    })
}

/// Seconds to whole milliseconds; `None` for negative, non-finite, or
/// out-of-range values.
fn seconds_to_ms(seconds: f64) -> Option<u64> {
    let duration = Duration::try_from_secs_f64(seconds).ok()?;
    u64::try_from(duration.as_millis()).ok()
}
