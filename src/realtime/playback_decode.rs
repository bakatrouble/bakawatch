//! Typed C2S playback command decode (`PLAN.md` §2.3, T11).
//!
//! [`decode_command`] validates the flat envelope through the `ws::schema`
//! structs (shape via serde, ranges below); [`apply_command`] in
//! [`super::playback`] mutates. `Err` means nack `invalid_payload`.

use serde_json::Value;

use super::playback::{
    MAX_PLAYBACK_RATE, MAX_POSITION_MS, MIN_PLAYBACK_RATE, PlaybackError, PlaybackOp,
};
use crate::api::ws::schema::ClientMessage;
use crate::api::ws::schema::c2s_playback::{
    PlaybackLoopPlaylistMessage, PlaybackLoopVideoMessage, PlaybackPauseMessage,
    PlaybackPlayMessage, PlaybackRateMessage, PlaybackSeekMessage,
};

/// One decoded C2S playback command: the `ws::schema` struct for the wire
/// message, validated for shape by serde and for ranges below.
#[derive(Clone, Debug)]
pub enum PlaybackCommand {
    Play(PlaybackPlayMessage),
    Pause(PlaybackPauseMessage),
    Seek(PlaybackSeekMessage),
    Rate(PlaybackRateMessage),
    LoopVideo(PlaybackLoopVideoMessage),
    LoopPlaylist(PlaybackLoopPlaylistMessage),
}

impl PlaybackCommand {
    /// Which of the six C2S playback commands this is.
    #[must_use]
    pub fn op(&self) -> PlaybackOp {
        match self {
            Self::Play(_) => PlaybackOp::Play,
            Self::Pause(_) => PlaybackOp::Pause,
            Self::Seek(_) => PlaybackOp::Seek,
            Self::Rate(_) => PlaybackOp::Rate,
            Self::LoopVideo(_) => PlaybackOp::LoopVideo,
            Self::LoopPlaylist(_) => PlaybackOp::LoopPlaylist,
        }
    }
}

/// Range-check one optional advisory playhead (`0..=1 day`).
fn check_current_time_ms(current: Option<f64>) -> Result<Option<f64>, PlaybackError> {
    if current.is_some_and(|v| !v.is_finite() || v < 0.0 || v > MAX_POSITION_MS) {
        return Err(PlaybackError::InvalidPayload);
    }
    Ok(current)
}

/// Range-check one seek target (`0..=1 day`).
fn check_target_ms(target: f64) -> Result<f64, PlaybackError> {
    if !target.is_finite() || target < 0.0 || target > MAX_POSITION_MS {
        return Err(PlaybackError::InvalidPayload);
    }
    Ok(target)
}

/// Range-check one playback rate (`0.25..=3.0`).
fn check_rate(rate: f64) -> Result<f64, PlaybackError> {
    if !rate.is_finite() || rate < MIN_PLAYBACK_RATE || rate > MAX_PLAYBACK_RATE {
        return Err(PlaybackError::InvalidPayload);
    }
    Ok(rate)
}

/// Range-check one decoded command's bounds. `Err` means nack
/// `invalid_payload`.
fn check_command(cmd: &PlaybackCommand) -> Result<(), PlaybackError> {
    match cmd {
        PlaybackCommand::Play(msg) => {
            check_current_time_ms(msg.current_time_ms)?;
        }
        PlaybackCommand::Pause(msg) => {
            check_current_time_ms(msg.current_time_ms)?;
        }
        PlaybackCommand::Seek(msg) => {
            check_target_ms(msg.target_ms)?;
        }
        PlaybackCommand::Rate(msg) => {
            check_rate(msg.playback_rate)?;
        }
        PlaybackCommand::LoopVideo(_) | PlaybackCommand::LoopPlaylist(_) => {}
    }
    Ok(())
}
/// Decode one playback command from the flat envelope value (the message
/// type plus its fields, as the handlers see them). Serde validates the
/// shape; [`check_command`] validates the bounds. `Err` means nack
/// `invalid_payload`.
pub fn decode_command(msg_type: &str, envelope: &Value) -> Result<PlaybackCommand, PlaybackError> {
    let op = PlaybackOp::from_message_type(msg_type).ok_or(PlaybackError::InvalidPayload)?;
    let invalid = |_: serde_json::Error| PlaybackError::InvalidPayload;
    let cmd = match op {
        PlaybackOp::Play => {
            PlaybackCommand::Play(serde_json::from_value(envelope.clone()).map_err(invalid)?)
        }
        PlaybackOp::Pause => {
            PlaybackCommand::Pause(serde_json::from_value(envelope.clone()).map_err(invalid)?)
        }
        PlaybackOp::Seek => {
            PlaybackCommand::Seek(serde_json::from_value(envelope.clone()).map_err(invalid)?)
        }
        PlaybackOp::Rate => {
            PlaybackCommand::Rate(serde_json::from_value(envelope.clone()).map_err(invalid)?)
        }
        PlaybackOp::LoopVideo => {
            PlaybackCommand::LoopVideo(serde_json::from_value(envelope.clone()).map_err(invalid)?)
        }
        PlaybackOp::LoopPlaylist => PlaybackCommand::LoopPlaylist(
            serde_json::from_value(envelope.clone()).map_err(invalid)?,
        ),
    };
    check_command(&cmd)?;
    Ok(cmd)
}

/// Build one playback command from its already-parsed typed message: no
/// re-decode, just the range checks. `Err` means nack `invalid_payload`,
/// like the old field reads did.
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
