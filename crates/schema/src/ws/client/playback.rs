//! Flat C2S playback commands (T11).
//!
//! Thin re-export of [`crate::shared::playback::command`]
//! plus the typed-message conversion (needs the [`ClientMessage`] union).
//! Owner or moderator only; guests are nacked before the handler runs.
//! Success answers nothing directly — the sender learns the new state through
//! the fanned-out `room:control`, like every other member.

use crate::shared::playback::command::check_command;
use crate::shared::{PlaybackCommand, PlaybackError};
use crate::ws::ClientMessage;

/// Build one playback command from its already-parsed typed message: no
/// re-decode, just the range checks. `Err` means nack `invalid_payload`.
pub fn command_from_message(msg: &ClientMessage) -> Result<PlaybackCommand, PlaybackError> {
    let cmd = match msg {
        ClientMessage::PlaybackPlay(inner) => PlaybackCommand::Play(inner.clone()),
        ClientMessage::PlaybackPause(inner) => PlaybackCommand::Pause(inner.clone()),
        ClientMessage::PlaybackSeek(inner) => PlaybackCommand::Seek(inner.clone()),
        ClientMessage::PlaybackRate(inner) => PlaybackCommand::Rate(inner.clone()),
        ClientMessage::PlaybackLoopVideo(inner) => PlaybackCommand::LoopVideo(inner.clone()),
        _ => return Err(PlaybackError::InvalidPayload),
    };
    check_command(&cmd)?;
    Ok(cmd)
}
