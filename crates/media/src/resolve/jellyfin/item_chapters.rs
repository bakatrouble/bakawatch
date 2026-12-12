//! Chapters of a Jellyfin item: `Chapters[]` (`StartPositionTicks`, `Name`)
//! as the seconds-based spans the shared chapter normaliser takes.
//!
//! Jellyfin gives only where each chapter starts, so a chapter ends where the
//! next one starts, and the last one at the runtime when the item has one.

use std::time::Duration;

use serde::Deserialize;

use crate::resolve::chapters::{RawChapter, normalize_chapters};
use bakawatch_schema::room::PlaylistChapter;

/// Jellyfin ticks are 100 ns units.
const NANOS_PER_TICK: u64 = 100;

/// One `Chapters[]` entry of an item.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ChapterDto {
    #[serde(default)]
    start_position_ticks: i64,
    #[serde(default)]
    name: Option<String>,
}

/// The item's chapters on its timeline, or an empty list when fewer than two
/// survive (see `resolve::chapters`).
#[must_use]
pub(super) fn item_chapters(
    chapters: &[ChapterDto],
    duration_secs: Option<u64>,
) -> Vec<PlaylistChapter> {
    let mut starts: Vec<(f64, String)> = chapters
        .iter()
        .map(|chapter| {
            (
                ticks_to_secs(chapter.start_position_ticks),
                chapter.name.clone().unwrap_or_default(),
            )
        })
        .collect();
    starts.sort_by(|left, right| left.0.total_cmp(&right.0));
    let runtime = duration_secs.map(|secs| Duration::from_secs(secs).as_secs_f64());
    let raw: Vec<RawChapter> = starts
        .iter()
        .enumerate()
        .map(|(index, (start, title))| {
            let next = starts.get(index + 1).map(|(next_start, _)| *next_start);
            RawChapter {
                start_secs: *start,
                end_secs: next.or(runtime).unwrap_or(*start),
                title: title.clone(),
            }
        })
        .collect();
    normalize_chapters(&raw, duration_secs)
}

/// Seconds for a tick count; negative ticks read as the start.
fn ticks_to_secs(ticks: i64) -> f64 {
    let nanos = u64::try_from(ticks)
        .unwrap_or(0)
        .saturating_mul(NANOS_PER_TICK);
    Duration::from_nanos(nanos).as_secs_f64()
}
