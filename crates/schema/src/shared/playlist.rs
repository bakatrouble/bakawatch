//! Playlist schemas: the queue and write-back commands (T12), the preview and
//! import S2C views, and the stored preview records.
//!
//! Pure serde message types plus the validated decode. The transport-level
//! `command_from_message(&ClientMessage)` helper lives in `bakawatch-ws`
//! (`ws::schema`) — it needs the `ClientMessage` union. The preview and import
//! views are S2C only; the local-media relay reads and P2P signal echoes live
//! in `bakawatch-ws`. The store encodes stored preview records, realtime builds them.

use serde::{Deserialize, Serialize};

use crate::ws::Envelope;

/// Why the queue advances: the skip button (`skip`, mutators only) or a
/// viewer's end-of-media report (`ended`, any joined member).
/// Wire strings are lowercase; serde enforces them on decode.
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdvanceReason {
    Skip,
    Ended,
}

crate::variant_name::variant_str!(AdvanceReason);

/// Advance the queue past its current item.
///
/// Applies only when `itemId` is the current item's id (duplicates and
/// stale reports are no-ops); the last item is never removed. `reason` is
/// `skip` (the skip button, owner/moderator only) or `ended` (a viewer's
/// end-of-media report, accepted from any joined member and deduped by id).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:advance"
pub struct PlaylistAdvanceMessage {
    /// Message name, fixed to `playlist:advance`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Id of the item expected to be current.
    pub item_id: String,
    /// `skip` or `ended`. Serde enforces the spelling; anything else nacks
    /// `invalid_payload`.
    pub reason: AdvanceReason,
}

/// Player write-back: record a playback error message for an item.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:item:error"
pub struct PlaylistItemErrorMessage {
    /// Message name, fixed to `playlist:item:error`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Item id the error belongs to.
    pub item_id: String,
    /// Playback error message.
    pub error: String,
}

/// Player write-back: record the duration for an item.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:item:duration"
pub struct PlaylistItemDurationMessage {
    /// Message name, fixed to `playlist:item:duration`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Item id the duration belongs to.
    pub item_id: String,
    /// Duration in seconds (preferred wire name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    /// Duration in milliseconds (accepted alias).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<f64>,
    /// Duration in seconds (accepted alias).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
}

/// Player write-back: set an item's title.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:item:title"
pub struct PlaylistItemTitleMessage {
    /// Message name, fixed to `playlist:item:title`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Item id to retitle.
    pub item_id: String,
    /// New display title.
    pub title: String,
}

/// One decoded C2S playlist command: the message struct for the wire
/// message. The transport decodes the flat envelope through this enum.
#[derive(Clone, Debug)]
pub enum PlaylistCommand {
    Advance(PlaylistAdvanceMessage),
    ItemError(PlaylistItemErrorMessage),
    ItemDuration(PlaylistItemDurationMessage),
    ItemTitle(PlaylistItemTitleMessage),
}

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
