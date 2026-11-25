//! Flat C2S presence messages.
//!
//! The three presence-related message types only (`participant:update`,
//! `seek:preview`, `viewer:media:preferences`). The local-media provider
//! messages (`local-media:chunk`, `local-media:ready`,
//! `local-media:abr:publish`, `viewer:remint`) live in `bakawatch-ws` —
//! realtime never decodes them.

use serde::{Deserialize, Serialize};

use crate::ws::Envelope;
use crate::ws::envelope::{opt_finite_lenient, opt_opt_string};

/// Presence heartbeat: per-viewer playback write-back (`paused`, `loading`,
/// `error`, `currentTimeMs`; all optional, provided fields patch).
///
/// Stored on the sender's participant entry and fanned out as
/// `presence:batch` (~2 s cadence, or on change). `currentTimeMs` must be
/// finite and `>= 0`; `error: null`/`""` clears the error.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "participant:update"
pub struct ParticipantUpdateMessage {
    /// Message name, fixed to `participant:update`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Whether the sender's player is paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    /// Whether the sender's player is buffering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loading: Option<bool>,
    /// Sender's playback error; `null`/`""` clears it. Absent means no
    /// change; explicit `null` clears — the nesting tells them apart, like
    /// the earlier field patch did.
    #[serde(
        default,
        deserialize_with = "opt_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub error: Option<Option<String>>,
    /// Sender's playhead in ms; finite and `>= 0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_time_ms: Option<f64>,
}

/// Live seek indicator while the seek bar is dragged (`targetMs` plus
/// `active`; `active: false` clears the preview).
///
/// Sets `playback.seekPreview` (never moves the anchor) and fans out
/// `room:control`. `targetMs` is required when `active` is true and must be
/// finite in `0..=1 day`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "seek:preview"
pub struct SeekPreviewMessage {
    /// Message name, fixed to `seek:preview`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Probe target in ms. Required when `active` is true; ignored when
    /// `active` is false (any shape reads as absent there, like the earlier
    /// handler which never validated the clearing path).
    #[serde(
        default,
        deserialize_with = "opt_finite_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub target_ms: Option<f64>,
    /// `true` sets the preview, `false` clears it. Required: a missing or
    /// wrongly typed flag nacks `invalid_payload`.
    pub active: bool,
}

/// Per-viewer per-item media choice (`itemId` plus `streamId` and/or
/// `textTrackId`; `null` clears that key).
///
/// `itemId` must exist in the playlist or the message nacks
/// `invalid_payload`. At most 50 items per viewer (oldest evicted). Stored
/// privately on the sender's entry: success answers nothing and fans out
/// nothing.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "viewer:media:preferences"
pub struct ViewerMediaPreferencesMessage {
    /// Message name, fixed to `viewer:media:preferences`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Playlist item the choice applies to; must exist in the playlist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// Rendition choice; `null` clears it. Absent means no change; explicit
    /// `null` clears — the nesting tells them apart, like the earlier patch did.
    #[serde(
        default,
        deserialize_with = "opt_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub stream_id: Option<Option<String>>,
    /// Caption-track choice (`null` disables captions explicitly). Absent
    /// means no change; explicit `null` clears.
    #[serde(
        default,
        deserialize_with = "opt_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub text_track_id: Option<Option<String>>,
    /// Audio-track choice (`audioTracks[].id`, `null` clears it to the
    /// item default). Absent means no change; explicit `null` clears.
    #[serde(
        default,
        deserialize_with = "opt_opt_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub audio_track_id: Option<Option<String>>,
}

/// Shared pointer on the video: `active: true` sets the sender's marker at
/// normalized `x`/`y` (both required, finite, `0..=1`, measured inside the
/// picture rect); `active: false` clears the sender's marker.
///
/// Sets `playback.pointers[sender]` and fans out `room:control`. Never moves
/// the playback anchor and never bumps the revision. Any joined viewer may
/// send it, guests included.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "cursor:point"
pub struct CursorPointMessage {
    /// Message name, fixed to `cursor:point`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// `true` places or moves the marker, `false` clears it. Required.
    pub active: bool,
    /// Horizontal position in the picture rect, `0..=1`. Required when `active`.
    #[serde(
        default,
        deserialize_with = "opt_finite_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub x: Option<f64>,
    /// Vertical position in the picture rect, `0..=1`. Required when `active`.
    #[serde(
        default,
        deserialize_with = "opt_finite_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub y: Option<f64>,
}
