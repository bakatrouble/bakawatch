//! Playback anchor block of the room state: the timeline anchor, the
//! playback flags, and the ephemeral live records (seek preview, pointers)
//! that ride along without moving the anchor.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::presence::{CursorPointer, SeekPreview};
use super::sponsor::SponsorPlayback;
use super::state::{LoopMode, PlaybackWait, StallNotice};

/// Playback anchor block of the room state.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playback {
    pub paused: bool,
    pub playback_rate: f64,
    pub timeline_anchor_ms: i64,
    pub server_now_ms: i64,
    pub video_loop: LoopMode,
    /// Live seek-bar probe; `None` while nobody previews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seek_preview: Option<SeekPreview>,
    /// Live shared pointers, keyed by user id: a viewer pointing at the video
    /// (`cursor:point`). Ephemeral like `seek_preview`: no revision bump, and
    /// cleared on release, on the TTL, on leave, and on item change.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub pointers: HashMap<String, CursorPointer>,
    /// Active buffering wait; `None` when the room is not waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<PlaybackWait>,
    /// Viewers whose current stall "Play anyway" released, keyed by user id
    /// with the `loadingSinceMs` of the released episode. A new stall (a new
    /// `loadingSinceMs`) waits again.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub waived: HashMap<String, i64>,
    /// Set when the last wait ended with viewers stalled past the cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stall_notice: Option<StallNotice>,
    /// SponsorBlock skip state of the current item; `None` until a segment is entered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsor: Option<Box<SponsorPlayback>>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            paused: true,
            playback_rate: 1.0,
            timeline_anchor_ms: 0,
            server_now_ms: 0,
            video_loop: LoopMode::Off,
            seek_preview: None,
            pointers: HashMap::new(),
            wait: None,
            waived: HashMap::new(),
            stall_notice: None,
            sponsor: None,
        }
    }
}
