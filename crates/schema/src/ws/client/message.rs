//! Typed inbound union: one variant per client message.
//!
//! The wire stays flat: `{type, requestId?, roomId?,
//! sourceUserId?, …fields inline}`. Each variant wraps its `ws::schema`
//! struct, which flattens the shared [`Envelope`](super::Envelope), so a
//! shape violation still nacks `invalid_payload` at the same spot.
//! Dispatch matches on this enum instead of a string-keyed router table;
//! unknown `type` values fail the parse and the transport answers
//! `invalid_payload`.
//!
//! `local-media:chunk` is the one variant that does not fit the shared
//! envelope: its `requestId` doubles as the parked-read id and is required,
//! and it carries no room. It keeps its own fields.

use serde::Deserialize;

use crate::shared::RoomJoinMessage;
use crate::shared::{
    CursorPointMessage, ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};
use crate::shared::{
    PlaybackPauseMessage, PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage,
    SponsorCancelMessage, SponsorUndoMessage,
};
use crate::shared::{
    PlaylistAdvanceMessage, PlaylistItemDurationMessage, PlaylistItemErrorMessage,
    PlaylistItemTitleMessage,
};
use crate::ws::Envelope;
use crate::ws::MessageKind;
use crate::ws::PlaylistPreviewMessage;
use crate::ws::{LocalMediaChunkMessage, LocalMediaReadyMessage, ViewerRemintMessage};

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
