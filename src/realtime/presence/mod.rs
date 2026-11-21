//! Presence, seek-preview, and viewer-preference mutations (SYNC-94/95/96).
//!
//! Pure `apply_*` functions over [`RoomState`](super::state::RoomState): the transport persists
//! (CAS on live, direct on fake) and fans out. The gate restricts these to owner/moderator;
//! the WS buckets for `seek:preview` and `participant:update` run in the router. Every failure
//! nacks `invalid_payload` (`room_not_found` for unknown rooms at the call site).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::playback::MAX_POSITION_MS;
use super::state::{Role, RoomState};
use crate::ws::schema::c2s_media::{
    ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage,
};
use crate::ws::schema::s2c::PresenceEntry;

/// Per-viewer per-item preference cap (oldest `updatedAt` evicted first).
pub const MAX_VIEWER_PREFERENCES: usize = 50;
/// Client error text cap, mirroring the old `errorMessageSchema` (300 chars).
pub const MAX_ERROR_LEN: usize = 300;
/// Preference/item id caps, mirroring the old `itemIdSchema` (1–128 chars).
pub const MAX_ID_LEN: usize = 128;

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

/// Handler failure: only `invalid_payload` (sender must be a participant and
/// every field must validate; unknown items reject the same way).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceError {
    InvalidPayload,
}

/// Trimmed bounded id (`1..=128` chars).
fn bounded_id(raw: &str) -> Result<String, PresenceError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ID_LEN {
        return Err(PresenceError::InvalidPayload);
    }
    Ok(trimmed.to_owned())
}

/// Apply `participant:update {paused?, loading?, error?, currentTimeMs?}`
/// from its decoded [`ParticipantUpdateMessage`]. Provided fields patch;
/// `error: null`/`""` clears. `currentTimeMs` must be finite and `>= 0`.
pub fn apply_participant_update(
    state: &mut RoomState,
    user_id: &str,
    msg: &ParticipantUpdateMessage,
    now_ms: i64,
) -> Result<(), PresenceError> {
    let participant = state
        .participants
        .get_mut(user_id)
        .ok_or(PresenceError::InvalidPayload)?;
    if let Some(paused) = msg.paused {
        participant.presence.paused = paused;
    }
    if let Some(loading) = msg.loading {
        participant.presence.loading = loading;
    }
    if let Some(current) = msg.current_time_ms {
        if !current.is_finite() || current < 0.0 {
            return Err(PresenceError::InvalidPayload);
        }
        participant.presence.current_time_ms = current;
    }
    if let Some(error) = &msg.error {
        match error {
            None => participant.presence.error = None,
            Some(text) => {
                let trimmed = text.trim();
                if trimmed.len() > MAX_ERROR_LEN {
                    return Err(PresenceError::InvalidPayload);
                }
                participant.presence.error = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            }
        }
    }
    participant.presence.updated_at = now_ms;
    state.updated_at = now_ms;
    Ok(())
}

/// Apply `seek:preview {active, targetMs?}` from its decoded
/// [`SeekPreviewMessage`]: `active: true` sets `playback.seekPreview`
/// (requires finite `targetMs` in `0..=1 day`); `active: false` clears it.
/// The playback anchor never moves.
pub fn apply_seek_preview(
    state: &mut RoomState,
    user_id: &str,
    msg: &SeekPreviewMessage,
    now_ms: i64,
) -> Result<(), PresenceError> {
    if !state.participants.contains_key(user_id) {
        return Err(PresenceError::InvalidPayload);
    }
    if !msg.active {
        state.playback.seek_preview = None;
        state.updated_at = now_ms;
        return Ok(());
    }
    let target = msg.target_ms.ok_or(PresenceError::InvalidPayload)?;
    if !target.is_finite() || target < 0.0 || target > MAX_POSITION_MS {
        return Err(PresenceError::InvalidPayload);
    }
    state.playback.seek_preview = Some(SeekPreview {
        user_id: user_id.to_owned(),
        target_ms: target,
        active: true,
        updated_at: now_ms,
    });
    state.updated_at = now_ms;
    Ok(())
}

/// Apply `viewer:media:preferences {itemId, streamId?, textTrackId?}` from
/// its decoded [`ViewerMediaPreferencesMessage`] to the sender's per-item
/// map (at least one of the two keys required; `null` clears that key).
/// `itemId` must exist in the playlist. Keeps at most
/// [`MAX_VIEWER_PREFERENCES`] items, evicting the oldest `updatedAt` first.
pub fn apply_viewer_preferences(
    state: &mut RoomState,
    user_id: &str,
    msg: &ViewerMediaPreferencesMessage,
    now_ms: i64,
) -> Result<(), PresenceError> {
    let item_id = msg
        .item_id
        .as_deref()
        .map(bounded_id)
        .ok_or(PresenceError::InvalidPayload)??;
    if !state.playlist.iter().any(|item| item.id == item_id) {
        return Err(PresenceError::InvalidPayload);
    }
    let stream = msg
        .stream_id
        .as_ref()
        .map(|opt| opt.as_deref().map(bounded_id).transpose())
        .transpose()?;
    let track = msg
        .text_track_id
        .as_ref()
        .map(|opt| opt.as_deref().map(bounded_id).transpose())
        .transpose()?;
    if stream.is_none() && track.is_none() {
        return Err(PresenceError::InvalidPayload);
    }
    let participant = state
        .participants
        .get_mut(user_id)
        .ok_or(PresenceError::InvalidPayload)?;
    // Strictly increasing per viewer: writes within one millisecond must not
    // tie, or the eviction below could drop the newest entry.
    let newest = participant
        .presence
        .preferences
        .values()
        .map(|pref| pref.updated_at)
        .max()
        .unwrap_or(0);
    let stamp = now_ms.max(newest.saturating_add(1));
    let entry = participant.presence.preferences.entry(item_id).or_default();
    if let Some(stream) = stream {
        entry.stream_id = stream;
    }
    if let Some(track) = track {
        entry.text_track_id = track;
    }
    entry.updated_at = stamp;
    let preferences = &mut participant.presence.preferences;
    while preferences.len() > MAX_VIEWER_PREFERENCES {
        let oldest = preferences
            .iter()
            .min_by_key(|(_, pref)| pref.updated_at)
            .map(|(id, _)| id.clone());
        if let Some(id) = oldest {
            preferences.remove(&id);
        } else {
            break;
        }
    }
    state.updated_at = now_ms;
    Ok(())
}

/// Wire name of a room role (`owner`, `moderator`, `guest`).
fn role_name(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Moderator => "moderator",
        Role::Guest => "guest",
    }
}

/// One `presence:batch` entry: identity plus the live heartbeat the Users strip renders.
/// Built from the typed [`PresenceEntry`], so the wire matches the AsyncAPI schema.
pub fn presence_entry(user_id: &str, state: &RoomState) -> Option<PresenceEntry> {
    let participant = state.participants.get(user_id)?;
    Some(PresenceEntry {
        user_id: user_id.to_owned(),
        role: role_name(participant.role).to_owned(),
        username: participant.username.clone(),
        connected_at: participant.connected_at,
        paused: participant.presence.paused,
        loading: participant.presence.loading,
        error: participant.presence.error.clone(),
        current_time_ms: participant.presence.current_time_ms,
        updated_at: participant.presence.updated_at,
    })
}

#[cfg(test)]
mod tests;
