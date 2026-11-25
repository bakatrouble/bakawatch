//! Presence fields of a room member: the media-preference record, the seek
//! preview, and the presence fields the snapshot carries.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Live seek-bar probe on [`Playback`](super::playback::Playback): set while dragging, cleared on release.
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeekPreview {
    pub user_id: String,
    pub target_ms: f64,
    pub active: bool,
    pub updated_at: i64,
}

/// A viewer's shared pointer on the video: `x`/`y` normalized `0..=1` inside
/// the picture rect; `updatedAt` drives the inactivity TTL.
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorPointer {
    pub x: f64,
    pub y: f64,
    pub updated_at: i64,
}

/// One viewer's choice for one playlist item: rendition (`streamId`), caption
/// track (`textTrackId`, `null` disables captions explicitly) and audio track
/// (`audioTrackId`).
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerMediaPreference {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_track_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_track_id: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
}

/// Presence write-back flattened onto [`Participant`](super::state::Participant):
/// the per-viewer heartbeat (`paused`, `loading`, `error`, `currentTimeMs`,
/// `updatedAt`) plus the per-item `preferences` map. All serde defaults so
/// pre-existing records parse unchanged.
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceFields {
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub loading: bool,
    /// Server clock (ms) when `loading` last turned on; `0` while not loading.
    /// The buffering wait measures a stall from here.
    #[serde(default)]
    pub loading_since_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub current_time_ms: f64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub preferences: HashMap<String, ViewerMediaPreference>,
}
