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

use crate::shared::{
    CursorPointMessage, ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};
use crate::shared::{
    PlaybackLoopVideoMessage, PlaybackPauseMessage, PlaybackPlayMessage, PlaybackRateMessage,
    PlaybackSeekMessage, SponsorCancelMessage, SponsorUndoMessage,
};
use crate::shared::{
    PlaylistAdvanceMessage, PlaylistItemDurationMessage, PlaylistItemErrorMessage,
    PlaylistItemTitleMessage, PlaylistSelectMessage,
};
use crate::shared::{RoomDeleteMessage, RoomJoinMessage};
use crate::ws::LocalMediaSignalMessage;
use crate::ws::MessageKind;
use crate::ws::PlaylistPreviewMessage;
use crate::ws::{
    AbrPublishMessage, LocalMediaChunkMessage, LocalMediaReadyMessage, ViewerRemintMessage,
};

/// Every client-to-server message, one variant per wire `type`.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type")]
#[serde(rename_all = "camelCase")]
/// @openapi
pub enum ClientMessage {
    /// Join or create a room.
    #[serde(rename = "room:join")]
    RoomJoin(RoomJoinMessage),
    /// Delete an owned room.
    #[serde(rename = "room:delete")]
    RoomDelete(RoomDeleteMessage),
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
    /// Set the video loop mode.
    #[serde(rename = "playback:loop:video")]
    PlaybackLoopVideo(PlaybackLoopVideoMessage),
    /// Cancel the pending SponsorBlock skip.
    #[serde(rename = "sponsorblock:cancel")]
    SponsorBlockCancel(SponsorCancelMessage),
    /// Undo the last automatic SponsorBlock skip.
    #[serde(rename = "sponsorblock:undo")]
    SponsorBlockUndo(SponsorUndoMessage),
    /// Set the playlist loop mode.
    /// Select an item (rejected with `selection_locked`: rows never switch the
    /// playing item).
    #[serde(rename = "playlist:select")]
    PlaylistSelect(PlaylistSelectMessage),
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
    /// ABR rendition-set publish for a parent file.
    #[serde(rename = "local-media:abr:publish")]
    LocalMediaAbrPublish(AbrPublishMessage),
    /// Range-route capability rotation.
    #[serde(rename = "viewer:remint")]
    ViewerRemint(ViewerRemintMessage),
    /// P2P WebRTC signal.
    #[serde(rename = "local-media:webrtc:signal")]
    LocalMediaSignal(LocalMediaSignalMessage),
}

impl ClientMessage {
    /// Wire message type (for telemetry and the mutation gate).
    #[must_use]
    pub fn message_type(&self) -> &'static str {
        match self {
            Self::RoomJoin(_) => "room:join",
            Self::RoomDelete(_) => "room:delete",
            Self::PlaybackPlay(_) => "playback:play",
            Self::PlaybackPause(_) => "playback:pause",
            Self::PlaybackSeek(_) => "playback:seek",
            Self::PlaybackRate(_) => "playback:rate",
            Self::PlaybackLoopVideo(_) => "playback:loop:video",
            Self::SponsorBlockCancel(_) => "sponsorblock:cancel",
            Self::SponsorBlockUndo(_) => "sponsorblock:undo",
            Self::PlaylistSelect(_) => "playlist:select",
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
            Self::LocalMediaAbrPublish(_) => "local-media:abr:publish",
            Self::ViewerRemint(_) => "viewer:remint",
            Self::LocalMediaSignal(_) => "local-media:webrtc:signal",
        }
    }

    /// Client-supplied dedupe id, when present. The chunk variant requires
    /// it (it addresses the parked read); every other variant carries the
    /// shared optional envelope field.
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::LocalMediaChunk(msg) => Some(msg.request_id.as_str()),
            Self::RoomJoin(msg) => msg.envelope.request_id.as_deref(),
            Self::RoomDelete(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaybackPlay(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaybackPause(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaybackSeek(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaybackRate(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaybackLoopVideo(msg) => msg.envelope.request_id.as_deref(),
            Self::SponsorBlockCancel(msg) => msg.envelope.request_id.as_deref(),
            Self::SponsorBlockUndo(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaylistSelect(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaylistAdvance(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaylistItemError(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaylistItemDuration(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaylistItemTitle(msg) => msg.envelope.request_id.as_deref(),
            Self::PlaylistPreview(msg) => msg.envelope.request_id.as_deref(),
            Self::ParticipantUpdate(msg) => msg.envelope.request_id.as_deref(),
            Self::SeekPreview(msg) => msg.envelope.request_id.as_deref(),
            Self::CursorPoint(msg) => msg.envelope.request_id.as_deref(),
            Self::ViewerMediaPreferences(msg) => msg.envelope.request_id.as_deref(),
            Self::LocalMediaReady(msg) => msg.envelope.request_id.as_deref(),
            Self::LocalMediaAbrPublish(msg) => msg.envelope.request_id.as_deref(),
            Self::ViewerRemint(msg) => msg.envelope.request_id.as_deref(),
            Self::LocalMediaSignal(msg) => msg.envelope.request_id.as_deref(),
        }
    }

    /// Target room slug: the shared envelope field, else `None` (the caller
    /// falls back to the socket's joined room). The chunk variant carries no
    /// room.
    #[must_use]
    pub fn room_slug(&self) -> Option<String> {
        match self {
            Self::LocalMediaChunk(_) => None,
            Self::RoomJoin(msg) => msg.envelope.room_slug(),
            Self::RoomDelete(msg) => msg.envelope.room_slug(),
            Self::PlaybackPlay(msg) => msg.envelope.room_slug(),
            Self::PlaybackPause(msg) => msg.envelope.room_slug(),
            Self::PlaybackSeek(msg) => msg.envelope.room_slug(),
            Self::PlaybackRate(msg) => msg.envelope.room_slug(),
            Self::PlaybackLoopVideo(msg) => msg.envelope.room_slug(),
            Self::SponsorBlockCancel(msg) => msg.envelope.room_slug(),
            Self::SponsorBlockUndo(msg) => msg.envelope.room_slug(),
            Self::PlaylistSelect(msg) => msg.envelope.room_slug(),
            Self::PlaylistAdvance(msg) => msg.envelope.room_slug(),
            Self::PlaylistItemError(msg) => msg.envelope.room_slug(),
            Self::PlaylistItemDuration(msg) => msg.envelope.room_slug(),
            Self::PlaylistItemTitle(msg) => msg.envelope.room_slug(),
            Self::PlaylistPreview(msg) => msg.envelope.room_slug(),
            Self::ParticipantUpdate(msg) => msg.envelope.room_slug(),
            Self::SeekPreview(msg) => msg.envelope.room_slug(),
            Self::CursorPoint(msg) => msg.envelope.room_slug(),
            Self::ViewerMediaPreferences(msg) => msg.envelope.room_slug(),
            Self::LocalMediaReady(msg) => msg.envelope.room_slug(),
            Self::LocalMediaAbrPublish(msg) => msg.envelope.room_slug(),
            Self::ViewerRemint(msg) => msg.envelope.room_slug(),
            Self::LocalMediaSignal(msg) => msg.envelope.room_slug(),
        }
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
            Self::RoomJoin(msg) => msg.envelope.source_user(),
            Self::RoomDelete(msg) => msg.envelope.source_user(),
            Self::PlaybackPlay(msg) => msg.envelope.source_user(),
            Self::PlaybackPause(msg) => msg.envelope.source_user(),
            Self::PlaybackSeek(msg) => msg.envelope.source_user(),
            Self::PlaybackRate(msg) => msg.envelope.source_user(),
            Self::PlaybackLoopVideo(msg) => msg.envelope.source_user(),
            Self::SponsorBlockCancel(msg) => msg.envelope.source_user(),
            Self::SponsorBlockUndo(msg) => msg.envelope.source_user(),
            Self::PlaylistSelect(msg) => msg.envelope.source_user(),
            Self::PlaylistAdvance(msg) => msg.envelope.source_user(),
            Self::PlaylistItemError(msg) => msg.envelope.source_user(),
            Self::PlaylistItemDuration(msg) => msg.envelope.source_user(),
            Self::PlaylistItemTitle(msg) => msg.envelope.source_user(),
            Self::PlaylistPreview(msg) => msg.envelope.source_user(),
            Self::ParticipantUpdate(msg) => msg.envelope.source_user(),
            Self::SeekPreview(msg) => msg.envelope.source_user(),
            Self::CursorPoint(msg) => msg.envelope.source_user(),
            Self::ViewerMediaPreferences(msg) => msg.envelope.source_user(),
            Self::LocalMediaReady(msg) => msg.envelope.source_user(),
            Self::LocalMediaAbrPublish(msg) => msg.envelope.source_user(),
            Self::ViewerRemint(msg) => msg.envelope.source_user(),
            Self::LocalMediaSignal(msg) => msg.envelope.source_user(),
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
            Self::LocalMediaSignal(_) => Some(MessageKind::WebrtcSignal),
            Self::PlaylistPreview(_) => Some(MessageKind::PlaylistPreview),
            _ => None,
        }
    }
}
