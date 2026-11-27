//! Typed detail of every action the room records.
//!
//! The persisted log stores one `{action, detail}` entry per mutation. This
//! module gives `detail` a shape per action code, so writers build values
//! instead of JSON maps and the snapshot projection has nothing to lift out.
//!
//! The wire spelling is unchanged: every variant serializes as the same
//! camelCase object the untyped writer used to build. A detail that does not
//! fit its action — an older code this server no longer records, a future
//! code, a non-object, or an object carrying fields this version does not
//! know — becomes [`StoredActionLogDetail::Unstructured`] and round-trips
//! verbatim, so a log written before this type existed still loads.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sponsor::SponsorCategory;
use super::state::Role;
use crate::shared::playlist::command::AdvanceReason;

/// Why ownership transferred. Serialized kebab-case (`join-missing`).
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferReason {
    Prune,
    Cleanup,
    JoinMissing,
}

impl TransferReason {
    /// Wire string for this reason.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prune => "prune",
            Self::Cleanup => "cleanup",
            Self::JoinMissing => "join-missing",
        }
    }
}

/// Why a buffering wait ended: playback resumed, a stall outlived the cap,
/// a user released the wait by playing, or a user pause cancelled it.
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WaitEndReason {
    Resumed,
    Capped,
    Released,
    Cancelled,
}

/// Outcome of a resolver run for one playlist item.
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolveStatus {
    Ready,
    Error,
}

/// Ownership moved: the old and new owner ids, and why it moved. `reason` is
/// absent on entries written before the reason was recorded.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OwnershipTransferredDetail {
    pub previous_owner_id: String,
    pub new_owner_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<TransferReason>,
}

/// Moderation target: the affected user and the role the entry is about (the
/// new role for a role change, the removed role for a kick).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParticipantTargetDetail {
    pub target_id: String,
    pub role: Role,
}

/// Play/pause: the frozen playhead, plus the client time the player reported
/// (advisory only).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackPauseDetail {
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_current_time_ms: Option<f64>,
}

/// Seek: where the room was and where it went, both on the item timeline.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSeekDetail {
    pub from_ms: i64,
    pub to_ms: i64,
}

/// Playback rate change.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackRateDetail {
    pub playback_rate: f64,
}

/// Automatic SponsorBlock skip: the segment, the playhead before the seek,
/// and the seek target.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSkipDetail {
    pub category: SponsorCategory,
    pub start_ms: i64,
    pub from_ms: i64,
    pub to_ms: i64,
}

/// A moderator cancelled the pending skip.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSkipCancelledDetail {
    pub category: SponsorCategory,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// A moderator undid the last automatic skip.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSkipUndoneDetail {
    pub category: SponsorCategory,
    pub from_ms: i64,
    pub to_ms: i64,
}

/// Buffering wait started: the held viewers and the item it holds.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackWaitStartDetail {
    pub viewers: Vec<String>,
    #[serde(default)]
    pub item_id: Option<String>,
}

/// Buffering wait ended. A settled wait (`resumed`/`capped`) lists the
/// viewers whose stall outlived the cap; a user-ended one
/// (`released`/`cancelled`) lists the viewers it was holding.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackWaitEndDetail {
    pub reason: WaitEndReason,
    pub waited_ms: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub viewers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capped: Vec<String>,
}

/// Item queued: a remote URL or a provider-held local file. `imported` is set
/// when the add came from a playlist import.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistAddDetail {
    pub item_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_media_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from_playlist_id: Option<String>,
}

/// Resolver result for one item: `ready` or `error`, with the error text and,
/// for a local file, its provider id.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistResolveDetail {
    pub item_id: String,
    pub status: ResolveStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_media_id: Option<String>,
}

/// Reorder: the source and destination positions.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistReorderDetail {
    pub from: usize,
    pub to: usize,
}

/// One playlist item named by its id (remove, retry).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistItemDetail {
    pub item_id: String,
}

/// Queue advance: the removed item and why it moved.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistAdvanceDetail {
    pub item_id: String,
    pub reason: AdvanceReason,
}

/// Player-reported item error.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistItemErrorDetail {
    pub item_id: String,
    pub error: String,
}

/// Player-reported item duration in seconds.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistItemDurationDetail {
    pub item_id: String,
    pub duration_seconds: f64,
}

/// Player-reported item title.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaylistItemTitleDetail {
    pub item_id: String,
    pub title: String,
}

/// Detail of one action this server records, keyed by the action code.
///
/// Serialized untagged: the variant's struct *is* the `detail` object, and
/// [`ActionLogDetail::action`] is the code the entry stores beside it.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ActionLogDetail {
    OwnershipTransferred(OwnershipTransferredDetail),
    ParticipantKick(ParticipantTargetDetail),
    ParticipantRole(ParticipantTargetDetail),
    PlaybackPause(PlaybackPauseDetail),
    PlaybackUnpause(PlaybackPauseDetail),
    PlaybackSeek(PlaybackSeekDetail),
    PlaybackRate(PlaybackRateDetail),
    PlaybackSkip(PlaybackSkipDetail),
    PlaybackSkipCancelled(PlaybackSkipCancelledDetail),
    PlaybackSkipUndone(PlaybackSkipUndoneDetail),
    PlaybackWaitStart(PlaybackWaitStartDetail),
    PlaybackWaitEnd(PlaybackWaitEndDetail),
    PlaylistAdd(PlaylistAddDetail),
    PlaylistResolve(PlaylistResolveDetail),
    PlaylistReorder(PlaylistReorderDetail),
    PlaylistRemove(PlaylistItemDetail),
    PlaylistRetry(PlaylistItemDetail),
    PlaylistAdvance(PlaylistAdvanceDetail),
    PlaylistItemError(PlaylistItemErrorDetail),
    PlaylistItemDuration(PlaylistItemDurationDetail),
    PlaylistItemTitle(PlaylistItemTitleDetail),
}

impl ActionLogDetail {
    /// Action code recorded beside this detail.
    #[must_use]
    pub fn action(&self) -> &'static str {
        match self {
            Self::OwnershipTransferred(_) => "ownership.transferred",
            Self::ParticipantKick(_) => "participant.kick",
            Self::ParticipantRole(_) => "participant.role",
            Self::PlaybackPause(_) => "playback:pause",
            Self::PlaybackUnpause(_) => "playback:unpause",
            Self::PlaybackSeek(_) => "playback:seek",
            Self::PlaybackRate(_) => "playback:rate",
            Self::PlaybackSkip(_) => "playback.skip",
            Self::PlaybackSkipCancelled(_) => "playback.skip.cancelled",
            Self::PlaybackSkipUndone(_) => "playback.skip.undone",
            Self::PlaybackWaitStart(_) => "playback:wait:start",
            Self::PlaybackWaitEnd(_) => "playback:wait:end",
            Self::PlaylistAdd(_) => "playlist.add",
            Self::PlaylistResolve(_) => "playlist.resolve",
            Self::PlaylistReorder(_) => "playlist.reorder",
            Self::PlaylistRemove(_) => "playlist.remove",
            Self::PlaylistRetry(_) => "playlist.retry",
            Self::PlaylistAdvance(_) => "playlist.advance",
            Self::PlaylistItemError(_) => "playlist.item_error",
            Self::PlaylistItemDuration(_) => "playlist.item_duration",
            Self::PlaylistItemTitle(_) => "playlist.item_title",
        }
    }
}

/// The stored `detail` of one log entry: a known action's shape, or JSON
/// from another server version kept verbatim.
///
/// Serialized untagged, so `Known` writes the detail object and
/// `Unstructured` writes the value it holds unchanged. The enum exists only
/// for the persisted record and the snapshot payload; writers construct
/// [`ActionLogDetail`].
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StoredActionLogDetail {
    Known(ActionLogDetail),
    /// JSON from an action this version does not model (older or future
    /// code, a non-object, or a known code with fields this version does not
    /// know). Never dropped, so a deploy never loses log rows.
    /// @openapi skip
    Unstructured(Value),
}

impl StoredActionLogDetail {
    /// Decode a stored `detail` against its action code. A value the action's
    /// shape does not accept (or an unknown action) is kept verbatim.
    #[must_use]
    pub fn decode(action: &str, detail: Value) -> Self {
        match action {
            "ownership.transferred" => Self::known(detail, ActionLogDetail::OwnershipTransferred),
            "participant.kick" => Self::known(detail, ActionLogDetail::ParticipantKick),
            "participant.role" => Self::known(detail, ActionLogDetail::ParticipantRole),
            "playback:pause" => Self::known(detail, ActionLogDetail::PlaybackPause),
            "playback:unpause" => Self::known(detail, ActionLogDetail::PlaybackUnpause),
            "playback:seek" => Self::known(detail, ActionLogDetail::PlaybackSeek),
            "playback:rate" => Self::known(detail, ActionLogDetail::PlaybackRate),
            "playback.skip" => Self::known(detail, ActionLogDetail::PlaybackSkip),
            "playback.skip.cancelled" => {
                Self::known(detail, ActionLogDetail::PlaybackSkipCancelled)
            }
            "playback.skip.undone" => Self::known(detail, ActionLogDetail::PlaybackSkipUndone),
            "playback:wait:start" => Self::known(detail, ActionLogDetail::PlaybackWaitStart),
            "playback:wait:end" => Self::known(detail, ActionLogDetail::PlaybackWaitEnd),
            "playlist.add" => Self::known(detail, ActionLogDetail::PlaylistAdd),
            "playlist.resolve" => Self::known(detail, ActionLogDetail::PlaylistResolve),
            "playlist.reorder" => Self::known(detail, ActionLogDetail::PlaylistReorder),
            "playlist.remove" => Self::known(detail, ActionLogDetail::PlaylistRemove),
            "playlist.retry" => Self::known(detail, ActionLogDetail::PlaylistRetry),
            "playlist.advance" => Self::known(detail, ActionLogDetail::PlaylistAdvance),
            "playlist.item_error" => Self::known(detail, ActionLogDetail::PlaylistItemError),
            "playlist.item_duration" => Self::known(detail, ActionLogDetail::PlaylistItemDuration),
            "playlist.item_title" => Self::known(detail, ActionLogDetail::PlaylistItemTitle),
            _ => Self::Unstructured(detail),
        }
    }

    /// Strict decode into `variant`; any shape mismatch keeps the raw value.
    fn known<T>(detail: Value, variant: fn(T) -> ActionLogDetail) -> Self
    where
        T: serde::de::DeserializeOwned,
    {
        match serde_json::from_value(detail.clone()) {
            Ok(parsed) => Self::Known(variant(parsed)),
            Err(_) => Self::Unstructured(detail),
        }
    }
}
