//! Client schemas.

pub mod media;
pub mod message;
pub mod signal;

use serde::{Deserialize, Serialize};

use crate::shared::playback::command::check_command;
use crate::shared::{PlaybackCommand, PlaybackError, PlaylistCommand};
use crate::ws::ClientMessage;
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
    /// `webrtc:signal`: 60 cells per 20 s, 4 cells per message.
    WebrtcSignal,
    /// `playlist:preview`: 30 per minute.
    PlaylistPreview,
    /// `room:join` attempt against a named room: 10 burst, one per 6 s.
    /// Spent before the join password is verified.
    RoomJoin,
}

// Flat C2S playback commands (T11).
//
// Thin re-export of [`crate::shared::playback::command`]
// plus the typed-message conversion (needs the [`ClientMessage`] union).
// Owner or moderator only; guests are nacked before the handler runs.
// Success answers nothing directly — the sender learns the new state through
// the fanned-out `room:control`, like every other member.

/// Build one playback command from its already-parsed typed message: no
/// re-decode, just the range checks. `Err` means nack `invalid_payload`.
pub fn playback_command_from_message(
    msg: &ClientMessage,
) -> Result<PlaybackCommand, PlaybackError> {
    let cmd = match msg {
        ClientMessage::PlaybackPlay(inner) => PlaybackCommand::Play(inner.clone()),
        ClientMessage::PlaybackPause(inner) => PlaybackCommand::Pause(inner.clone()),
        ClientMessage::PlaybackSeek(inner) => PlaybackCommand::Seek(inner.clone()),
        ClientMessage::PlaybackRate(inner) => PlaybackCommand::Rate(inner.clone()),
        ClientMessage::PlaybackLoopVideo(inner) => PlaybackCommand::LoopVideo(inner.clone()),
        ClientMessage::SponsorBlockCancel(inner) => PlaybackCommand::SponsorCancel(inner.clone()),
        ClientMessage::SponsorBlockUndo(inner) => PlaybackCommand::SponsorUndo(inner.clone()),
        _ => return Err(PlaybackError::InvalidPayload),
    };
    check_command(&cmd)?;
    Ok(cmd)
}

// Typed C2S playlist command union: decode the flat envelope into one of
// the five socket-kept `playlist:*` message structs.
//
// Thin re-export of [`crate::shared::playlist::command`] for
// the command enum and the envelope decode; the typed-message conversion
// stays here — it needs the [`ClientMessage`] union.

/// Build one playlist command from its already-parsed typed message: no
/// re-decode. `Err` is the wire-shaped decode failure the caller maps to
/// `invalid_payload`.
pub fn playlist_command_from_message(
    msg: &ClientMessage,
) -> Result<PlaylistCommand, serde_json::Error> {
    match msg {
        ClientMessage::PlaylistSelect(inner) => Ok(PlaylistCommand::Select(inner.clone())),
        ClientMessage::PlaylistAdvance(inner) => Ok(PlaylistCommand::Advance(inner.clone())),
        ClientMessage::PlaylistItemError(inner) => Ok(PlaylistCommand::ItemError(inner.clone())),
        ClientMessage::PlaylistItemDuration(inner) => {
            Ok(PlaylistCommand::ItemDuration(inner.clone()))
        }
        ClientMessage::PlaylistItemTitle(inner) => Ok(PlaylistCommand::ItemTitle(inner.clone())),
        _ => Err(serde::de::Error::custom("not a playlist command")),
    }
}

// Flat C2S playlist ingest: preview (T23).
//
// Owner or moderator only. Preview answers
// `playlist:preview:result` on the sender's socket only. Adds and import
// moved to REST (`src/rest/playlist.rs`); their reducers live in
// [`bakawatch_realtime::playlist::cmd`], [`bakawatch_realtime::playlist::local`],
// and [`bakawatch_realtime::playlist::import`].

/// SSRF-gated flat playlist enumeration (T23, 30/min per room+user).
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
