//! Flat C2S playback commands (T11, PLAN §2.3).
//!
//! Owner or moderator only (§2.4); guests are nacked before the handler runs.
//! Success answers nothing directly — the sender learns the new state through
//! the fanned-out `room:control`, like every other member.

use serde::{Deserialize, Serialize};

use super::{opt_bool_lenient, opt_string_lenient};
use crate::realtime::state::LoopMode;

/// Unpause / start playback (T11). `currentTimeMs` is advisory only.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:play"
pub struct PlaybackPlayMessage {
    /// Message name, fixed to `playback:play`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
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
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Advisory client playhead in ms, `0..=86400000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_time_ms: Option<f64>,
}

/// Seek the playhead (T11). Bucketed at 30 cells per 15 s (§2.7).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:seek"
pub struct PlaybackSeekMessage {
    /// Message name, fixed to `playback:seek`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Seek target in ms, `0..=86400000`; clamped to the item duration.
    pub target_ms: f64,
    /// `true` for a scrub report made while the seek is still in progress. The
    /// room position moves, but no action-log entry is written; the final seek
    /// (without this flag) is logged once. Only `true` counts; any other
    /// shape reads as absent, like the old handler.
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
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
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
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Loop mode: `off` / `once` / `always`.
    pub mode: LoopMode,
}

/// Set the playlist loop mode (T11).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playback:loop:playlist"
pub struct PlaybackLoopPlaylistMessage {
    /// Message name, fixed to `playback:loop:playlist`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Loop mode: `off` / `once` / `always`.
    pub mode: LoopMode,
}
