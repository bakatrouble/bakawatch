//! Chapter list for a resolved item (SYNC-260).
//!
//! The extractor's chapters (`start_time`/`end_time` in seconds) become
//! millisecond spans on the item timeline: malformed spans are dropped, the
//! rest are sorted by start, clamped to the known duration, and each one ends
//! where the next begins. A list with fewer than two chapters is no chapter
//! list at all, so the seekbar stays as it is for it.

use std::time::Duration;

use bakawatch_schema::room::PlaylistChapter;
use yt_dlp::model::chapter::Chapter;

/// Chapter spans for an item, or an empty list when fewer than two survive.
#[must_use]
pub fn build_chapters(raw: &[Chapter], duration_secs: Option<u64>) -> Vec<PlaylistChapter> {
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
fn span(chapter: &Chapter, limit_ms: Option<u64>) -> Option<PlaylistChapter> {
    let start_ms = seconds_to_ms(chapter.start_time)?;
    let mut end_ms = seconds_to_ms(chapter.end_time)?;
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
        title: chapter
            .title
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_owned(),
    })
}

/// Seconds to whole milliseconds; `None` for negative, non-finite, or
/// out-of-range values.
fn seconds_to_ms(seconds: f64) -> Option<u64> {
    let duration = Duration::try_from_secs_f64(seconds).ok()?;
    u64::try_from(duration.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(start: f64, end: f64, title: Option<&str>) -> Chapter {
        Chapter {
            start_time: start,
            end_time: end,
            title: title.map(str::to_owned),
        }
    }

    #[test]
    fn sorts_clamps_and_keeps_titles() {
        let raw = [
            chapter(60.0, 120.0, Some(" Second ")),
            chapter(0.0, 60.0, Some("First")),
            chapter(120.0, 400.0, None),
        ];
        let built = build_chapters(&raw, Some(200));
        assert_eq!(
            built,
            vec![
                PlaylistChapter {
                    start_ms: 0,
                    end_ms: 60_000,
                    title: "First".to_owned(),
                },
                PlaylistChapter {
                    start_ms: 60_000,
                    end_ms: 120_000,
                    title: "Second".to_owned(),
                },
                PlaylistChapter {
                    start_ms: 120_000,
                    end_ms: 200_000,
                    title: String::new(),
                },
            ]
        );
    }

    #[test]
    fn drops_malformed_and_out_of_range_spans() {
        let raw = [
            chapter(f64::NAN, 10.0, Some("nan")),
            chapter(-5.0, 10.0, Some("negative")),
            chapter(30.0, 30.0, Some("empty")),
            chapter(40.0, 20.0, Some("reversed")),
            chapter(0.0, 10.0, Some("ok")),
            chapter(10.0, 20.0, Some("later")),
            chapter(500.0, 600.0, Some("after the end")),
        ];
        let titles: Vec<String> = build_chapters(&raw, Some(100))
            .into_iter()
            .map(|c| c.title)
            .collect();
        assert_eq!(titles, vec!["ok".to_owned(), "later".to_owned()]);
    }

    #[test]
    fn fewer_than_two_chapters_yield_none() {
        assert!(build_chapters(&[], Some(100)).is_empty());
        assert!(build_chapters(&[chapter(0.0, 50.0, Some("only"))], Some(100)).is_empty());
    }

    #[test]
    fn overlapping_chapters_end_where_the_next_starts() {
        let raw = [chapter(0.0, 50.0, None), chapter(30.0, 90.0, None)];
        let built = build_chapters(&raw, None);
        assert_eq!(built.len(), 2);
        assert_eq!(built[0].end_ms, 30_000);
        assert_eq!(built[1].end_ms, 90_000);
    }

    #[test]
    fn unknown_duration_keeps_end_times() {
        let raw = [chapter(0.0, 50.0, None), chapter(50.0, 500.0, None)];
        let built = build_chapters(&raw, None);
        assert_eq!(built[1].end_ms, 500_000);
    }
}
