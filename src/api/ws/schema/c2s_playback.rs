//! Flat C2S playback commands (T11, PLAN §2.3).
//!
//! Thin re-export of [`bakasync_domain::playback_msg`] (SYNC-204 step 3)
//! plus the typed-message conversion (needs the [`ClientMessage`] union).
//! Owner or moderator only (§2.4); guests are nacked before the handler runs.
//! Success answers nothing directly — the sender learns the new state through
//! the fanned-out `room:control`, like every other member.

use super::c2s::ClientMessage;

pub use bakasync_domain::playback_msg::{
    PlaybackCommand, PlaybackError, PlaybackOp, decode_command,
};
pub use bakasync_domain::playback_msg::{
    PlaybackLoopPlaylistMessage, PlaybackLoopVideoMessage, PlaybackPauseMessage,
    PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage, check_command,
};

/// Build one playback command from its already-parsed typed message: no
/// re-decode, just the range checks. `Err` means nack `invalid_payload`.
pub fn command_from_message(msg: &ClientMessage) -> Result<PlaybackCommand, PlaybackError> {
    let cmd = match msg {
        ClientMessage::PlaybackPlay(inner) => PlaybackCommand::Play(inner.clone()),
        ClientMessage::PlaybackPause(inner) => PlaybackCommand::Pause(inner.clone()),
        ClientMessage::PlaybackSeek(inner) => PlaybackCommand::Seek(inner.clone()),
        ClientMessage::PlaybackRate(inner) => PlaybackCommand::Rate(inner.clone()),
        ClientMessage::PlaybackLoopVideo(inner) => PlaybackCommand::LoopVideo(inner.clone()),
        ClientMessage::PlaybackLoopPlaylist(inner) => PlaybackCommand::LoopPlaylist(inner.clone()),
        _ => return Err(PlaybackError::InvalidPayload),
    };
    check_command(&cmd)?;
    Ok(cmd)
}
