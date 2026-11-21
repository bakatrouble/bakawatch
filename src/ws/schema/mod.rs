//! Flat WebSocket message schemas for the AsyncAPI document (`PLAN.md` §2.3).
//!
//! The wire envelope is flat: `{type, requestId?, sourceUserId?, …fields
//! inline}`. Every struct here models one message exactly that way — the
//! discriminator `type`, the optional envelope meta (`requestId`,
//! `sourceUserId`), and the message fields side by side. S2C events that
//! carry a nested `payload` object model it as an ordinary typed message
//! field.
//!
//! These types run at runtime: emitters serialise them and handlers decode
//! them (`build.rs` reads the doc comments (`@openapi`, `@channel`) and
//! writes `docs/asyncapi/asyncapi.yaml`).
//! Doc comments become schema descriptions, and each message's `type` is
//! pinned to its wire name with a `const`.

pub mod c2s;
pub mod c2s_media;
pub mod c2s_playback;
pub mod c2s_playlist;
pub mod c2s_playlist_cmd;
pub mod c2s_playlist_ingest;
pub mod c2s_room;
pub mod c2s_signal;
pub mod s2c;
pub mod s2c_envelope;
pub mod s2c_media;
pub mod s2c_notices;

mod channels;

/// Lenient decoders shared by the C2S structs. The earlier handlers were
/// selectively lenient (room lookups ignored wrong types, clearing paths
/// ignored unvalidated fields); these helpers preserve that shape-by-shape
/// so a decode failure still means exactly what the earlier field reads rejected.
///
/// Lenient optional string: anything that is not a string reads as absent,
/// matching the earlier room lookups which ignored wrongly typed values and fell
/// back to the socket's joined room.
pub(crate) fn opt_string_lenient<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(
        <Option<String> as serde::Deserialize>::deserialize(deserializer)
            .ok()
            .flatten(),
    )
}

/// Lenient optional finite number: anything that is not a JSON number reads
/// as absent, matching the earlier handlers which ignored wrongly typed values
/// in positions they never validated (e.g. `targetMs` on a clearing
/// `seek:preview`). Positions that require the value reject the absence
/// afterwards with `invalid_payload`.
pub(crate) fn opt_finite_lenient<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(<Option<f64> as serde::Deserialize>::deserialize(deserializer).unwrap_or(None))
}

/// Nullable optional string: absent reads as `None` (no change); an
/// explicit `null` reads as `Some(None)` (clear); a string reads as
/// `Some(Some(_))`. Any other shape is a decode error. This preserves the
/// earlier patch semantics where absent and `null` meant different things.
pub(crate) fn opt_opt_string<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(<Option<String> as serde::Deserialize>::deserialize(
        deserializer,
    )?))
}

/// Lenient optional bool: anything that is not a bool (including a wrongly
/// typed `inProgress`) reads as absent, matching the earlier handler which only
/// honored `inProgress: true` and ignored every other shape.
pub(crate) fn opt_bool_lenient<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(<Option<bool> as serde::Deserialize>::deserialize(deserializer).unwrap_or(None))
}

/// Shared inbound envelope for every client message (PLAN §2.3, flat).
///
/// The wire stays flat: `{type, requestId?, roomId?, sourceUserId?, …fields
/// inline}`. Each C2S struct flattens this so the three meta fields are
/// declared once; [`ClientMessage`](c2s::ClientMessage) exposes them
/// per variant for dispatch (room lookup, rate-limit key, dedupe). `room_id`
/// stays lenient like the old field reads: a wrongly typed value reads as
/// absent and the socket's joined room applies.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct Envelope {
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Room slug the message targets (SYNC-186: the wire keeps the slug);
    /// falls back to the socket's joined room when absent.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
}

impl Envelope {
    /// Trimmed non-empty room slug, if any.
    #[must_use]
    pub fn room_slug(&self) -> Option<String> {
        self.room_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// Trimmed non-empty sender identity, if any.
    #[must_use]
    pub fn source_user(&self) -> Option<String> {
        self.source_user_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }
}

pub use c2s::ClientMessage;
pub use s2c_envelope::ServerMessage;

pub use c2s_media::{
    AbrPublishMessage, LocalMediaChunkMessage, LocalMediaReadyMessage, ParticipantUpdateMessage,
    SeekPreviewMessage, ViewerMediaPreferencesMessage, ViewerRemintMessage,
};
pub use c2s_playback::{
    PlaybackLoopPlaylistMessage, PlaybackLoopVideoMessage, PlaybackPauseMessage,
    PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage,
};
pub use c2s_playlist::{
    PlaylistAdvanceMessage, PlaylistItemDurationMessage, PlaylistItemErrorMessage,
    PlaylistItemTitleMessage, PlaylistSelectMessage,
};
pub use c2s_playlist_cmd::{PlaylistCommand, decode_playlist_command};
pub use c2s_playlist_ingest::PlaylistPreviewMessage;
pub use c2s_room::{RoomDeleteMessage, RoomJoinMessage};
pub use c2s_signal::{LocalMediaSignalMessage, SignalBody};
pub use s2c::{
    PlaybackPosition, PresenceBatchBody, PresenceBatchMessage, PresenceEntry, RoomControlMessage,
    RoomControlPayload, RoomPlaybackPayload, RoomSnapshotMessage, RoomSnapshotPayload,
    RoomStateView, RoomStructurePayload, snapshot_payload,
};
pub use s2c_media::{
    AddedItemView, EntryIssueView, ImportOutcome, ImportResultMessage, LocalMediaReadMessage,
    LocalMediaReadyReplyMessage, LocalMediaSignalReceiveMessage, PreviewEntryView,
    PreviewResultMessage,
};
pub use s2c_notices::{
    AdmissionChangedMessage, AdmissionChangedPayload, RoomDeletedMessage, RoomDeletedPayload,
    RoomErrorMessage, RoomErrorPayload, RoomJoinRejectedMessage, RoomJoinRejectedPayload,
    SessionCapabilitiesMessage, SessionCapabilitiesPayload, SessionClockMessage,
    SessionClockPayload,
};
