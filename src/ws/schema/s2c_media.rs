//! Flat S2C media events: preview/import results, relay reads, ABR replies,
//! and the forwarded P2P signal.

use serde::{Deserialize, Serialize};

use super::c2s_signal::SignalBody;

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

/// Ask the provider for `[start, end]` of a local file (L01, S2C).
///
/// `targetUserId` addresses the owner's socket; other members ignore it.
/// Fully flat: no nested `payload` object.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:read"
pub struct LocalMediaReadMessage {
    /// Message name, fixed to `local-media:read`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the read belongs to.
    pub room_id: String,
    /// Parked read this addresses; doubles as the `requestId` dedupe id.
    pub request_id: String,
    /// Owner socket this targets.
    pub target_user_id: String,
    /// Provider's local media id.
    pub local_media_id: String,
    /// First byte wanted (inclusive).
    pub start: u64,
    /// Last byte wanted (inclusive).
    pub end: u64,
}

impl LocalMediaReadMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "local-media:read";

    /// Build the byte-range read for `target_user_id`'s sockets.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        room_id: &str,
        request_id: &str,
        target_user_id: &str,
        local_media_id: &str,
        start: u64,
        end: u64,
    ) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            request_id: request_id.to_owned(),
            target_user_id: target_user_id.to_owned(),
            local_media_id: local_media_id.to_owned(),
            start,
            end,
        }
    }
}

/// ABR stored reply for a parent file (L03, S2C side of `local-media:ready`).
///
/// Sent to the publishing provider after the record is stored; the room
/// learns the new renditions through `room:snapshot` instead.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:ready"
pub struct LocalMediaReadyReplyMessage {
    /// Message name, fixed to `local-media:ready`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the media belongs to.
    pub room_id: String,
    /// Parent local media id the ABR record was stored on.
    pub local_media_id: String,
    /// Always `true`: the stored ABR record is ready.
    pub ready: bool,
}

impl LocalMediaReadyReplyMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "local-media:ready";

    /// Build the stored-ABR reply for a parent file.
    #[must_use]
    pub fn new(room_id: &str, local_media_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            local_media_id: local_media_id.to_owned(),
            ready: true,
        }
    }
}

/// Forwarded P2P signal (L02, S2C side of `local-media:webrtc:signal`).
///
/// Rebuilt from the validated C2S fields with the sender as `fromUserId`;
/// unknown C2S fields are stripped. Delivered to the target user's sockets
/// only — never fanned out to the room.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:webrtc:signal"
pub struct LocalMediaSignalReceiveMessage {
    /// Message name, fixed to `local-media:webrtc:signal`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room both peers share.
    pub room_id: String,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Signaling sender.
    pub from_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: SignalBody,
}

impl LocalMediaSignalReceiveMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "local-media:webrtc:signal";

    /// Build the forwarded signal echo from the validated C2S fields.
    #[must_use]
    pub fn new(
        room_id: &str,
        from_user_id: &str,
        local_media_id: &str,
        signal: SignalBody,
    ) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            local_media_id: local_media_id.to_owned(),
            from_user_id: from_user_id.to_owned(),
            signal,
        }
    }
}
