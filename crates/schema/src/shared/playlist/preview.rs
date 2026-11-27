//! Stored playlist preview records: the preview entries and the record the
//! store keeps under `playlist:preview:{id}`. The store encodes and decodes
//! them; realtime builds and reads them.

use serde::{Deserialize, Serialize};

use super::import::PreviewEntryView;

/// One stored preview entry; [`PreviewEntry::view`] renders the S2C shape
/// (`{entryId, index, title, durationSeconds?, isLive, duplicate,
/// unavailable?, thumbnailUrl?}` — the stored `url` never goes on the wire
/// here).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewEntry {
    /// Stable within the preview: `entry-{index}`.
    pub entry_id: String,
    /// 0-based position in the (possibly truncated) preview.
    pub index: usize,
    /// Video URL, kept server-side for the T24 import re-check.
    pub url: String,
    /// Entry title.
    pub title: String,
    /// Duration in seconds, when known.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duration_secs: Option<f64>,
    /// Always false: flat entries carry no live flag (live items are marked
    /// during lazy resolution).
    #[serde(default)]
    pub is_live: bool,
    /// Same canonical URL already in the room playlist or repeated inside
    /// this preview.
    #[serde(default)]
    pub duplicate: bool,
    /// Unavailability reason; absent when the entry can be imported.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub unavailable: Option<String>,
    /// Minted proxy URL of the thumbnail (Jellyfin entries with a Primary
    /// image). Never the keyed upstream URL.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub thumbnail_url: Option<String>,
}

impl PreviewEntry {
    /// S2C view of one entry (no stored URL).
    #[must_use]
    pub fn view(&self) -> PreviewEntryView {
        PreviewEntryView {
            entry_id: self.entry_id.clone(),
            index: self.index,
            title: self.title.clone(),
            duration_seconds: self.duration_secs,
            is_live: self.is_live,
            duplicate: self.duplicate,
            unavailable: self.unavailable.clone(),
            thumbnail_url: self.thumbnail_url.clone(),
        }
    }
}

/// Stored preview record: bound to the room and the caller (T24 checks both
/// before importing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewRecord {
    /// Random 16-byte url-safe id.
    pub preview_id: String,
    /// Room the preview was taken for.
    pub room_id: String,
    /// Caller (account uid or anonymous user id) that requested it.
    pub caller_id: String,
    /// Entries after truncation.
    pub entries: Vec<PreviewEntry>,
    /// True when enumeration was cut at `PLAYLIST_IMPORT_MAX_ITEMS`.
    pub truncated: bool,
    /// Entries the source listed before the cut (`totalCount` on the wire).
    #[serde(default)]
    pub total_count: usize,
}
