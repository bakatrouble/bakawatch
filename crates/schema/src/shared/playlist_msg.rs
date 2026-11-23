//! Flat C2S playlist queue and write-back commands (T12).
//!
//! Pure serde message types plus the validated decode. The transport-level
//! `command_from_message(&ClientMessage)` helper lives in `bakasync-ws`
//! (`ws::schema`) — it needs the `ClientMessage` union.

use serde::{Deserialize, Serialize};

use crate::ws::envelope::Envelope;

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

impl AdvanceReason {
    /// Wire spelling, for the action log and the advance gate.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Ended => "ended",
        }
    }
}

/// Select an item by position (bounds-checked; the wire rejects it: rows
/// never switch the playing item).
///
/// Rejected: the playlist is a queue and row clicks must never switch the
/// playing item. The server answers `room:error` / `selection_locked`; use
/// `playlist:advance` to move the playing item.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:select"
pub struct PlaylistSelectMessage {
    /// Message name, fixed to `playlist:select`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// 0-based playlist position. The select op is rejected with
    /// `selection_locked` without reading the position, so an absent index
    /// defaults (the payload is never touched either).
    #[serde(default)]
    pub index: u64,
}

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
    Select(PlaylistSelectMessage),
    Advance(PlaylistAdvanceMessage),
    ItemError(PlaylistItemErrorMessage),
    ItemDuration(PlaylistItemDurationMessage),
    ItemTitle(PlaylistItemTitleMessage),
}

/// Decode one playlist command from the flat envelope value (the message
/// type plus its fields, as the handlers see them). Serde validates the
/// shape; range checks stay on the typed structs at the call site. `Err` is
/// the wire-shaped decode failure the caller maps to `invalid_payload`.
pub fn decode_playlist_command(
    msg_type: &str,
    envelope: &serde_json::Value,
) -> Result<PlaylistCommand, serde_json::Error> {
    match msg_type {
        "playlist:select" => serde_json::from_value(envelope.clone()).map(PlaylistCommand::Select),
        "playlist:advance" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::Advance)
        }
        "playlist:item:error" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::ItemError)
        }
        "playlist:item:duration" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::ItemDuration)
        }
        "playlist:item:title" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::ItemTitle)
        }
        _ => Err(serde::de::Error::custom(format!(
            "unknown playlist message type: {msg_type}"
        ))),
    }
}
