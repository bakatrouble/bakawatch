//! Presence value types: the per-viewer heartbeat flattened onto
//! [`Participant`](crate::state::Participant) and the live seek-bar probe on
//! [`Playback`](crate::state::Playback).
//!
//! Moved from `bakasync::realtime::presence` (SYNC-202 step 1): these three
//! structs are pure serde value types with no wire-schema dependency. The
//! `apply_*` mutation functions, [`PresenceError`], the validation bounds,
//! and the presence tests stay in the monolith — they decode the WS C2S
//! message types.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Live seek-bar probe on [`Playback`](super::state::Playback): set while dragging, cleared on release.
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeekPreview {
    pub user_id: String,
    pub target_ms: f64,
    pub active: bool,
    pub updated_at: i64,
}

/// One viewer's choice for one playlist item: rendition (`streamId`) and/or
/// caption track (`textTrackId`, `null` disables captions explicitly).
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerMediaPreference {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_track_id: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub current_time_ms: f64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub preferences: HashMap<String, ViewerMediaPreference>,
}
