//! Flat S2C media events: preview/import results.
//!
//! The preview/import view types only. The local-media relay reads, ABR
//! replies, and P2P signal echoes live in `bakawatch-ws` — realtime never
//! builds them.

use serde::{Deserialize, Serialize};

/// S2C view of one stored preview entry (no stored URL): matches
/// [`crate::realtime::playlist_preview::PreviewEntry::view`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PreviewEntryView {
    /// Stable within the preview: `entry-{index}`.
    pub entry_id: String,
    /// 0-based position in the (possibly truncated) preview.
    pub index: usize,
    /// Entry title.
    pub title: String,
    /// Duration in seconds, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    /// Always false: flat entries carry no live flag.
    pub is_live: bool,
    /// Same canonical URL already in the room playlist or repeated inside
    /// this preview.
    pub duplicate: bool,
    /// Unavailability reason; absent when the entry can be imported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    /// Minted proxy URL of the entry's thumbnail, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
}

/// Stored preview enumeration for one `playlist:preview` (T23).
///
/// Answers the sender's socket only. Entries render without the stored URL;
/// `truncated` marks cuts at `PLAYLIST_IMPORT_MAX_ITEMS`, and `totalCount`
/// is the number of entries the source listed before the cut.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:preview:result"
pub struct PreviewResultMessage {
    /// Message name, fixed to `playlist:preview:result`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Preview id to pass to `playlist:import`.
    pub preview_id: String,
    /// True when enumeration was cut at the import cap.
    pub truncated: bool,
    /// Entries the source listed before the import cap was applied.
    pub total_count: usize,
    /// `{entryId, index, title, durationSeconds?, isLive, duplicate,
    /// unavailable?, thumbnailUrl?}` entries.
    pub entries: Vec<PreviewEntryView>,
}

impl PreviewResultMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "playlist:preview:result";

    /// Build the preview result for `preview_id`.
    #[must_use]
    pub fn new(
        preview_id: String,
        truncated: bool,
        total_count: usize,
        entries: Vec<PreviewEntryView>,
    ) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            preview_id,
            truncated,
            total_count,
            entries,
        }
    }
}

/// One imported entry: the preview id plus the new playlist item id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AddedItemView {
    /// Preview entry id (`entry-{index}`).
    pub entry_id: String,
    /// New playlist item id.
    pub item_id: String,
}

/// One entry that was not added: preview id plus the reason.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct EntryIssueView {
    /// Preview entry id (or the unknown id the client sent).
    pub entry_id: String,
    /// `unknown_entry` / `duplicate` / `playlist_limit`, or the failure reason.
    pub reason: String,
}

/// Shared per-entry import outcome: entries that became items plus the
/// skipped/failed issues, as answered by the REST import route.
/// @openapi
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOutcome {
    /// Entries that became playlist items, in request order.
    pub added: Vec<AddedItemView>,
    /// Entries not added without an error.
    pub skipped: Vec<EntryIssueView>,
    /// Entries not added because of an error.
    pub failed: Vec<EntryIssueView>,
}

impl ImportOutcome {
    /// Build the per-entry outcome.
    #[must_use]
    pub fn new(
        added: Vec<AddedItemView>,
        skipped: Vec<EntryIssueView>,
        failed: Vec<EntryIssueView>,
    ) -> Self {
        Self {
            added,
            skipped,
            failed,
        }
    }
}
