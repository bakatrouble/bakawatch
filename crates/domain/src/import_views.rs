//! Flat S2C media events: preview/import results.
//!
//! Moved from `bakasync::api::ws::schema::s2c_media` (SYNC-204 step 3): the
//! preview/import view types only. The local-media relay reads, ABR replies,
//! and P2P signal echoes stay in the monolith — realtime never builds them.
//! The monolith re-exports from `api::ws::schema::s2c_media`.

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
}

/// Stored preview enumeration for one `playlist:preview` (T23).
///
/// Answers the sender's socket only. Entries render without the stored URL;
/// `truncated` marks cuts at `PLAYLIST_IMPORT_MAX_ITEMS`.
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
    /// `{entryId, index, title, durationSeconds?, isLive, duplicate,
    /// unavailable?}` entries.
    pub entries: Vec<PreviewEntryView>,
}

impl PreviewResultMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "playlist:preview:result";

    /// Build the preview result for `preview_id`.
    #[must_use]
    pub fn new(preview_id: String, truncated: bool, entries: Vec<PreviewEntryView>) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            preview_id,
            truncated,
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
/// skipped/failed issues. Nested by the WS `playlist:import:result` event
/// and the REST import response so both carry one definition.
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

/// Per-entry import outcome (T24).
///
/// Answers the sender's socket only; `outcome` carries `added`
/// (`{entryId, itemId}`) plus skipped/failed (`{entryId, reason}`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:import:result"
pub struct ImportResultMessage {
    /// Message name, fixed to `playlist:import:result`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Shared per-entry outcome.
    pub outcome: ImportOutcome,
}

impl ImportResultMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "playlist:import:result";

    /// Build the per-entry import outcome.
    #[must_use]
    pub fn new(
        added: Vec<AddedItemView>,
        skipped: Vec<EntryIssueView>,
        failed: Vec<EntryIssueView>,
    ) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            outcome: ImportOutcome::new(added, skipped, failed),
        }
    }
}
