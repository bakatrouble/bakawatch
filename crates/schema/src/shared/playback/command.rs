//! Typed C2S playback commands (T11).
//!
//! Pure serde message types plus the validated decode. The transport-level
//! `command_from_message(&ClientMessage)` helper lives in `bakawatch-ws`
//! (`ws::schema`) — it needs the `ClientMessage` union.

use serde::{Deserialize, Serialize};

use crate::room::LoopMode;
use crate::ws::Envelope;
use crate::ws::envelope::opt_bool_lenient;

/// Position cap (ms): one day. Larger is rejected.
pub const MAX_POSITION_MS: f64 = 86_400_000.0;
/// `playback:rate` bounds (0.25–3.0). Out-of-range is rejected, never clamped.
pub const MIN_PLAYBACK_RATE: f64 = 0.25;
/// `playback:rate` upper bound.
pub const MAX_PLAYBACK_RATE: f64 = 3.0;

/// The C2S playback commands (six T11 commands, two SponsorBlock commands).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaybackOp {
    Play,
    Pause,
    Seek,
    Rate,
    LoopVideo,
    SponsorCancel,
    SponsorUndo,
}

impl PlaybackOp {
    /// Every command, for router registration.
    pub const ALL: [Self; 7] = [
        Self::Play,
        Self::Pause,
        Self::Seek,
        Self::Rate,
        Self::LoopVideo,
        Self::SponsorCancel,
        Self::SponsorUndo,
    ];

    /// Wire message type.
    #[must_use]
    pub fn message_type(self) -> &'static str {
        match self {
            Self::Play => "playback:play",
            Self::Pause => "playback:pause",
            Self::Seek => "playback:seek",
            Self::Rate => "playback:rate",
            Self::LoopVideo => "playback:loop:video",
            Self::SponsorCancel => "sponsorblock:cancel",
            Self::SponsorUndo => "sponsorblock:undo",
        }
    }

    /// Parse a wire message type.
    #[must_use]
    pub fn from_message_type(msg_type: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|op| op.message_type() == msg_type)
            .copied()
    }
}

/// Handler failure: only `invalid_payload` (guests never get this far).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackError {
    InvalidPayload,
}

/// Unpause / start playback (T11). `currentTimeMs` is advisory only.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:play"
pub struct PlaybackPlayMessage {
    /// Message name, fixed to `playback:play`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Advisory client playhead in ms, `0..=86400000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_time_ms: Option<f64>,
}

/// Pause playback (T11). `currentTimeMs` is advisory only.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:pause"
pub struct PlaybackPauseMessage {
    /// Message name, fixed to `playback:pause`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Advisory client playhead in ms, `0..=86400000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_time_ms: Option<f64>,
}

/// Seek the playhead (T11). Bucketed at 30 cells per 15 s.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:seek"
pub struct PlaybackSeekMessage {
    /// Message name, fixed to `playback:seek`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Seek target in ms, `0..=86400000`; clamped to the item duration.
    pub target_ms: f64,
    /// `true` for a scrub report made while the seek is still in progress. The
    /// room position moves, but no action-log entry is written; the final seek
    /// (without this flag) is logged once. Only `true` counts; any other
    /// shape reads as absent.
    #[serde(
        default,
        deserialize_with = "opt_bool_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub in_progress: Option<bool>,
}

/// Change the playback rate (T11). Out-of-range rates are rejected.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:rate"
pub struct PlaybackRateMessage {
    /// Message name, fixed to `playback:rate`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// New rate, `0.25..=3.0`.
    pub playback_rate: f64,
}

/// Set the video (single-item) loop mode (T11).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:loop:video"
pub struct PlaybackLoopVideoMessage {
    /// Message name, fixed to `playback:loop:video`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Loop mode: `off` / `once` / `always`.
    pub mode: LoopMode,
}

/// Cancel the room's pending SponsorBlock skip (owner or moderator).
/// The room plays through that segment.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "sponsorblock:cancel"
pub struct SponsorCancelMessage {
    /// Message name, fixed to `sponsorblock:cancel`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
}

/// Undo the room's last automatic SponsorBlock skip (owner or moderator):
/// seeks back to the segment start, which then plays through.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "sponsorblock:undo"
pub struct SponsorUndoMessage {
    /// Message name, fixed to `sponsorblock:undo`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
}

/// One decoded C2S playback command: the message struct for the wire
/// message, validated for shape by serde and for ranges below.
#[derive(Clone, Debug)]
pub enum PlaybackCommand {
    Play(PlaybackPlayMessage),
    Pause(PlaybackPauseMessage),
    Seek(PlaybackSeekMessage),
    Rate(PlaybackRateMessage),
    LoopVideo(PlaybackLoopVideoMessage),
    SponsorCancel(SponsorCancelMessage),
    SponsorUndo(SponsorUndoMessage),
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
            Self::SponsorCancel(_) => PlaybackOp::SponsorCancel,
            Self::SponsorUndo(_) => PlaybackOp::SponsorUndo,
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
pub fn check_command(cmd: &PlaybackCommand) -> Result<(), PlaybackError> {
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
        PlaybackCommand::LoopVideo(_)
        | PlaybackCommand::SponsorCancel(_)
        | PlaybackCommand::SponsorUndo(_) => {}
    }
    Ok(())
}

/// Decode one playback command from the flat envelope value (the message
/// type plus its fields, as the handlers see them). Serde validates the
/// shape; bounds are validated below. `Err` means nack `invalid_payload`.
pub fn decode_command(
    msg_type: &str,
    envelope: &serde_json::Value,
) -> Result<PlaybackCommand, PlaybackError> {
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
        PlaybackOp::SponsorCancel => PlaybackCommand::SponsorCancel(
            serde_json::from_value(envelope.clone()).map_err(invalid)?,
        ),
        PlaybackOp::SponsorUndo => {
            PlaybackCommand::SponsorUndo(serde_json::from_value(envelope.clone()).map_err(invalid)?)
        }
    };
    check_command(&cmd)?;
    Ok(cmd)
}
