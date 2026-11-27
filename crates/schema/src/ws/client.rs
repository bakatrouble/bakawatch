//! Client-to-server schemas: the typed inbound union, the per-kind rate-limit
//! buckets, the playback and playlist command conversions, the playlist preview
//! message, and the local-media provider and viewer messages.
//!
//! The wire stays flat (`{type, requestId?, roomId?, sourceUserId?, …}`); each
//! variant wraps its `ws::schema` struct. Presence message types live in
//! [`crate::shared::room::presence`]. `local-media:chunk` keeps its own fields:
//! its `requestId` doubles as the parked-read id and it carries no room.

use serde::{Deserialize, Serialize};

use crate::shared::{
    CursorPointMessage, ParticipantUpdateMessage, PlaybackCommand, PlaybackError,
    PlaybackPauseMessage, PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage,
    PlaylistAdvanceMessage, PlaylistCommand, PlaylistItemDurationMessage, PlaylistItemErrorMessage,
    PlaylistItemTitleMessage, RoomJoinMessage, SeekPreviewMessage, SponsorCancelMessage,
    SponsorUndoMessage, ViewerMediaPreferencesMessage,
};
use crate::ws::Envelope;

// Rate-limit kind of a client message: which bucket it draws from.

/// WS message kinds with a per-`(room, user)` bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessageKind {
    /// `seek:preview`: 480 per 24 s.
    SeekPreview,
    /// `playback:seek`: 600 cells, one per 10 ms (sustained 100 per second).
    PlaybackSeek,
    /// `playback:play` and `playback:pause` share one bucket: 20 cells, one
    /// per 250 ms (sustained 4 per second), so a double click or key repeat
    /// fits.
    PlaybackToggle,
    /// `participant:update`: 30 per 15 s.
    ParticipantUpdate,
    /// `cursor:point`: 60 cells, one per 50 ms (sustained 20 per second).
    CursorPoint,
    /// `playlist:preview`: 30 per minute.
    PlaylistPreview,
    /// `room:join` attempt against a named room: 10 burst, one per 6 s.
    /// Spent before the join password is verified.
    RoomJoin,
}

// Flat C2S playback commands.
//
// Thin re-export of [`crate::shared::playback`]
// plus the typed-message conversion (needs the [`ClientMessage`] union).
// Owner or moderator only; guests are nacked before the handler runs.
// Success answers nothing directly — the sender learns the new state through
// the fanned-out `room:control`, like every other member.

impl TryFrom<&ClientMessage> for PlaybackCommand {
    type Error = PlaybackError;

    /// Build one playback command from its already-parsed typed message: no
    /// re-decode, just the range checks. `Err` means nack `invalid_payload`.
    fn try_from(msg: &ClientMessage) -> Result<Self, Self::Error> {
        let cmd = match msg {
            ClientMessage::PlaybackPlay(inner) => PlaybackCommand::Play(inner.clone()),
            ClientMessage::PlaybackPause(inner) => PlaybackCommand::Pause(inner.clone()),
            ClientMessage::PlaybackSeek(inner) => PlaybackCommand::Seek(inner.clone()),
            ClientMessage::PlaybackRate(inner) => PlaybackCommand::Rate(inner.clone()),
            ClientMessage::SponsorBlockCancel(inner) => {
                PlaybackCommand::SponsorCancel(inner.clone())
            }
            ClientMessage::SponsorBlockUndo(inner) => PlaybackCommand::SponsorUndo(inner.clone()),
            _ => return Err(PlaybackError::InvalidPayload),
        };
        cmd.validate()?;
        Ok(cmd)
    }
}

// Typed C2S playlist command union: decode the flat envelope into one of
// the four socket-kept `playlist:*` message structs.
//
// Thin re-export of [`crate::shared::playlist`] for
// the command enum and the envelope decode; the typed-message conversion
// stays here — it needs the [`ClientMessage`] union.

/// The message is not one of the four playlist command variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotPlaylistCommand;

impl TryFrom<&ClientMessage> for PlaylistCommand {
    type Error = NotPlaylistCommand;

    /// Build one playlist command from its already-parsed typed message: no
    /// re-decode. `Err` is the refusal the caller maps to `invalid_payload`.
    fn try_from(msg: &ClientMessage) -> Result<Self, Self::Error> {
        match msg {
            ClientMessage::PlaylistAdvance(inner) => Ok(Self::Advance(inner.clone())),
            ClientMessage::PlaylistItemError(inner) => Ok(Self::ItemError(inner.clone())),
            ClientMessage::PlaylistItemDuration(inner) => Ok(Self::ItemDuration(inner.clone())),
            ClientMessage::PlaylistItemTitle(inner) => Ok(Self::ItemTitle(inner.clone())),
            _ => Err(NotPlaylistCommand),
        }
    }
}

// Flat C2S playlist ingest: preview.
//
// Owner or moderator only. Preview answers
// `playlist:preview:result` on the sender's socket only. Adds and import
// moved to REST (`src/rest/playlist.rs`); their reducers live in
// [`bakawatch_realtime::playlist::cmd`], [`bakawatch_realtime::playlist::local`],
// and [`bakawatch_realtime::playlist::import`].

/// SSRF-gated flat playlist enumeration (30/min per room+user).
///
/// The record is stored under `playlist:preview:{previewId}` (TTL 900 s) and
/// answered with `playlist:preview:result` on the sender's socket.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:preview"
pub struct PlaylistPreviewMessage {
    /// Message name, fixed to `playlist:preview`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Playlist URL to enumerate.
    pub url: String,
}

/// Every client-to-server message, one variant per wire `type`.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type")]
#[serde(rename_all = "camelCase")]
/// @openapi
pub enum ClientMessage {
    /// Join or create a room.
    #[serde(rename = "room:join")]
    RoomJoin(RoomJoinMessage),
    /// Unpause playback.
    #[serde(rename = "playback:play")]
    PlaybackPlay(PlaybackPlayMessage),
    /// Pause playback.
    #[serde(rename = "playback:pause")]
    PlaybackPause(PlaybackPauseMessage),
    /// Seek the playhead.
    #[serde(rename = "playback:seek")]
    PlaybackSeek(PlaybackSeekMessage),
    /// Change the playback rate.
    #[serde(rename = "playback:rate")]
    PlaybackRate(PlaybackRateMessage),
    /// Cancel the pending SponsorBlock skip.
    #[serde(rename = "sponsorblock:cancel")]
    SponsorBlockCancel(SponsorCancelMessage),
    /// Undo the last automatic SponsorBlock skip.
    #[serde(rename = "sponsorblock:undo")]
    SponsorBlockUndo(SponsorUndoMessage),
    /// Advance the queue past its current item.
    #[serde(rename = "playlist:advance")]
    PlaylistAdvance(PlaylistAdvanceMessage),
    /// Player write-back: record a playback error for an item.
    #[serde(rename = "playlist:item:error")]
    PlaylistItemError(PlaylistItemErrorMessage),
    /// Player write-back: record the duration for an item.
    #[serde(rename = "playlist:item:duration")]
    PlaylistItemDuration(PlaylistItemDurationMessage),
    /// Player write-back: set an item's title.
    #[serde(rename = "playlist:item:title")]
    PlaylistItemTitle(PlaylistItemTitleMessage),
    /// SSRF-gated flat playlist enumeration.
    #[serde(rename = "playlist:preview")]
    PlaylistPreview(PlaylistPreviewMessage),
    /// Presence heartbeat.
    #[serde(rename = "participant:update")]
    ParticipantUpdate(ParticipantUpdateMessage),
    /// Live seek indicator.
    #[serde(rename = "seek:preview")]
    SeekPreview(SeekPreviewMessage),
    /// Shared pointer on the video (`active`, normalized `x`/`y`).
    #[serde(rename = "cursor:point")]
    CursorPoint(CursorPointMessage),
    /// Per-viewer per-item media choice.
    #[serde(rename = "viewer:media:preferences")]
    ViewerMediaPreferences(ViewerMediaPreferencesMessage),
    /// Provider answer to a parked `local-media:read`.
    #[serde(rename = "local-media:chunk")]
    LocalMediaChunk(LocalMediaChunkMessage),
    /// Provider presence + relay meta publish.
    #[serde(rename = "local-media:ready")]
    LocalMediaReady(LocalMediaReadyMessage),
    /// Range-route capability rotation.
    #[serde(rename = "viewer:remint")]
    ViewerRemint(ViewerRemintMessage),
}

impl ClientMessage {
    /// Wire message type (for telemetry and the mutation gate).
    #[must_use]
    pub fn message_type(&self) -> &'static str {
        match self {
            Self::RoomJoin(_) => "room:join",
            Self::PlaybackPlay(_) => "playback:play",
            Self::PlaybackPause(_) => "playback:pause",
            Self::PlaybackSeek(_) => "playback:seek",
            Self::PlaybackRate(_) => "playback:rate",
            Self::SponsorBlockCancel(_) => "sponsorblock:cancel",
            Self::SponsorBlockUndo(_) => "sponsorblock:undo",
            Self::PlaylistAdvance(_) => "playlist:advance",
            Self::PlaylistItemError(_) => "playlist:item:error",
            Self::PlaylistItemDuration(_) => "playlist:item:duration",
            Self::PlaylistItemTitle(_) => "playlist:item:title",
            Self::PlaylistPreview(_) => "playlist:preview",
            Self::ParticipantUpdate(_) => "participant:update",
            Self::SeekPreview(_) => "seek:preview",
            Self::CursorPoint(_) => "cursor:point",
            Self::ViewerMediaPreferences(_) => "viewer:media:preferences",
            Self::LocalMediaChunk(_) => "local-media:chunk",
            Self::LocalMediaReady(_) => "local-media:ready",
            Self::ViewerRemint(_) => "viewer:remint",
        }
    }

    /// The shared envelope, when the variant carries one. The chunk variant
    /// keeps its own fields and returns `None`.
    #[must_use]
    pub fn envelope(&self) -> Option<&Envelope> {
        match self {
            Self::LocalMediaChunk(_) => None,
            Self::RoomJoin(msg) => Some(&msg.envelope),
            Self::PlaybackPlay(msg) => Some(&msg.envelope),
            Self::PlaybackPause(msg) => Some(&msg.envelope),
            Self::PlaybackSeek(msg) => Some(&msg.envelope),
            Self::PlaybackRate(msg) => Some(&msg.envelope),
            Self::SponsorBlockCancel(msg) => Some(&msg.envelope),
            Self::SponsorBlockUndo(msg) => Some(&msg.envelope),
            Self::PlaylistAdvance(msg) => Some(&msg.envelope),
            Self::PlaylistItemError(msg) => Some(&msg.envelope),
            Self::PlaylistItemDuration(msg) => Some(&msg.envelope),
            Self::PlaylistItemTitle(msg) => Some(&msg.envelope),
            Self::PlaylistPreview(msg) => Some(&msg.envelope),
            Self::ParticipantUpdate(msg) => Some(&msg.envelope),
            Self::SeekPreview(msg) => Some(&msg.envelope),
            Self::CursorPoint(msg) => Some(&msg.envelope),
            Self::ViewerMediaPreferences(msg) => Some(&msg.envelope),
            Self::LocalMediaReady(msg) => Some(&msg.envelope),
            Self::ViewerRemint(msg) => Some(&msg.envelope),
        }
    }

    /// Client-supplied dedupe id, when present. The chunk variant requires
    /// it (it addresses the parked read); every other variant carries the
    /// shared optional envelope field.
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::LocalMediaChunk(msg) => Some(msg.request_id.as_str()),
            _ => self.envelope().and_then(|env| env.request_id.as_deref()),
        }
    }

    /// Target room slug: the shared envelope field, else `None` (the caller
    /// falls back to the socket's joined room). The chunk variant carries no
    /// room.
    #[must_use]
    pub fn room_slug(&self) -> Option<String> {
        self.envelope().and_then(Envelope::room_slug)
    }

    /// Sender identity from the shared envelope, when present.
    #[must_use]
    pub fn source_user_id(&self) -> Option<String> {
        match self {
            Self::LocalMediaChunk(msg) => msg
                .source_user_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            _ => self.envelope().and_then(Envelope::source_user),
        }
    }

    /// Hot-message WS bucket, if any. `room:join` has no bucket.
    #[must_use]
    pub fn rate_limit_kind(&self) -> Option<MessageKind> {
        match self {
            Self::SeekPreview(_) => Some(MessageKind::SeekPreview),
            Self::CursorPoint(_) => Some(MessageKind::CursorPoint),
            Self::PlaybackSeek(_) => Some(MessageKind::PlaybackSeek),
            Self::PlaybackPlay(_) | Self::PlaybackPause(_) => Some(MessageKind::PlaybackToggle),
            Self::ParticipantUpdate(_) => Some(MessageKind::ParticipantUpdate),
            Self::PlaylistPreview(_) => Some(MessageKind::PlaylistPreview),
            _ => None,
        }
    }
}

/// Provider answer to a parked `local-media:read`.
///
/// JSON form carries base64 `data` (or `error`); the binary fast path
/// (`u32 BE id-len || requestId || raw bytes`) carries bytes only. Late or
/// unknown `requestId`s are dropped silently. The inline `requestId` doubles
/// as the envelope dedupe id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:chunk"
pub struct LocalMediaChunkMessage {
    /// Message name, fixed to `local-media:chunk`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Parked read this answers; doubles as the `requestId` dedupe id.
    pub request_id: String,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Media the bytes belong to (JSON form only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_media_id: Option<String>,
    /// Raw bytes, base64-encoded (JSON form only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Provider failure message for this request (JSON form only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Provider presence + relay meta publish.
///
/// `ready: false` unmarks the socket and may invalidate the room's viewers.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:ready"
pub struct LocalMediaReadyMessage {
    /// Message name, fixed to `local-media:ready`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Provider's local media id.
    pub local_media_id: String,
    /// Display name of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// File size in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// MIME type of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// `false` unmarks the provider; defaults to `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
}

/// Range-route capability rotation.
///
/// Answers `session:capabilities` + `viewerToken` on the sender's socket.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "viewer:remint"
pub struct ViewerRemintMessage {
    /// Message name, fixed to `viewer:remint`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
}

impl ClientMessage {
    /// The user id a `room:join` names, when this message is one.
    #[must_use]
    pub fn join_user_id(&self) -> Option<String> {
        let ClientMessage::RoomJoin(join) = self else {
            return None;
        };
        join.user_id.clone()
    }
}
