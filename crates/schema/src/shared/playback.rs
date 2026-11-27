//! Typed C2S playback commands (T11).
//!
//! Pure serde message types plus the validated decode. The transport-level
//! `command_from_message(&ClientMessage)` helper lives in `bakawatch-ws`
//! (`ws::schema`) — it needs the `ClientMessage` union.

use serde::{Deserialize, Serialize};

use crate::ws::Envelope;

/// Position cap (ms): one day. Larger is rejected.
pub const MAX_POSITION_MS: f64 = 86_400_000.0;
/// `playback:rate` bounds (0.25–3.0). Out-of-range is rejected, never clamped.
pub const MIN_PLAYBACK_RATE: f64 = 0.25;
/// `playback:rate` upper bound.
pub const MAX_PLAYBACK_RATE: f64 = 3.0;

/// The C2S playback commands (four T11 commands, two SponsorBlock commands).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaybackOp {
    Play,
    Pause,
    Seek,
    Rate,
    SponsorCancel,
    SponsorUndo,
}

impl PlaybackOp {
    /// Every command, for router registration.
    pub const ALL: [Self; 6] = [
        Self::Play,
        Self::Pause,
        Self::Seek,
        Self::Rate,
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
            Self::SponsorCancel => "sponsorblock:cancel",
            Self::SponsorUndo => "sponsorblock:undo",
        }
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
        deserialize_with = "crate::lenient::opt_lenient",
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
    SponsorCancel(SponsorCancelMessage),
    SponsorUndo(SponsorUndoMessage),
}

impl From<&PlaybackCommand> for PlaybackOp {
    /// Which of the six C2S playback commands this is.
    fn from(cmd: &PlaybackCommand) -> Self {
        match cmd {
            PlaybackCommand::Play(_) => Self::Play,
            PlaybackCommand::Pause(_) => Self::Pause,
            PlaybackCommand::Seek(_) => Self::Seek,
            PlaybackCommand::Rate(_) => Self::Rate,
            PlaybackCommand::SponsorCancel(_) => Self::SponsorCancel,
            PlaybackCommand::SponsorUndo(_) => Self::SponsorUndo,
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

impl PlaybackCommand {
    /// Range-check this command's bounds. `Err` means nack `invalid_payload`.
    pub fn validate(&self) -> Result<(), PlaybackError> {
        match self {
            Self::Play(msg) => {
                check_current_time_ms(msg.current_time_ms)?;
            }
            Self::Pause(msg) => {
                check_current_time_ms(msg.current_time_ms)?;
            }
            Self::Seek(msg) => {
                let target = msg.target_ms;
                if !target.is_finite() || target < 0.0 || target > MAX_POSITION_MS {
                    return Err(PlaybackError::InvalidPayload);
                }
            }
            Self::Rate(msg) => {
                let rate = msg.playback_rate;
                if !rate.is_finite() || !(MIN_PLAYBACK_RATE..=MAX_PLAYBACK_RATE).contains(&rate) {
                    return Err(PlaybackError::InvalidPayload);
                }
            }
            Self::SponsorCancel(_) | Self::SponsorUndo(_) => {}
        }
        Ok(())
    }
}

// Playback mode on the wire: how a resolved source is played.

/// How the source is expected to play.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackMode {
    /// Browser fetches the source URLs itself.
    Direct,
    /// Browser must go through our relay; T20 mints the proxy tokens.
    Relay,
}
