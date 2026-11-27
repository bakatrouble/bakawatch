//! Presence, seek-preview, shared-pointer, and viewer-preference mutations.
//!
//! Pure `apply_*` functions over [`RoomState`](crate::room::RoomState): the transport persists
//! (CAS on live, direct on fake) and fans out. The gate restricts these to owner/moderator;
//! the WS buckets for `seek:preview` and `participant:update` run in the router. Every failure
//! nacks `invalid_payload` (`room_not_found` for unknown rooms at the call site).

use crate::instant::from_unix_millis;
use crate::room::{Role, RoomState};
use crate::shared::PresenceEntry;
use crate::shared::playback::MAX_POSITION_MS;
use crate::shared::{ParticipantUpdateMessage, SeekPreviewMessage, ViewerMediaPreferencesMessage};

use crate::room::SeekPreview;

mod cursor;

pub use cursor::CURSOR_POINT_TTL_MS;

/// Per-viewer per-item preference cap (oldest `updatedAt` evicted first).
pub const MAX_VIEWER_PREFERENCES: usize = 50;
/// Client error text cap (300 chars, mirrors `errorMessageSchema`).
pub const MAX_ERROR_LEN: usize = 300;
/// Preference/item id caps (1–128 chars, mirrors `itemIdSchema`).
pub const MAX_ID_LEN: usize = 128;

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

/// One `presence:batch` entry: identity plus the nested presence heartbeat.
/// Built from the typed [`PresenceEntry`], so the wire matches the AsyncAPI schema.
#[must_use]
pub fn presence_entry(user_id: &str, state: &RoomState) -> Option<PresenceEntry> {
    let participant = state.participants.get(user_id)?;
    Some(PresenceEntry {
        user_id: user_id.to_owned(),
        role: participant.role,
        username: participant.username.clone(),
        connected_at: participant.connected_at,
        presence: participant.presence.clone(),
    })
}

/// How long a participant may go without its first heartbeat before it is
/// treated as a leftover row (the viewers list hides stale viewers at the
/// same age).
pub const UNHEARTBEATED_GRACE_MS: i64 = 60_000;

impl RoomState {
    /// Guests that never sent a heartbeat (`updatedAt` still `0`) and joined
    /// before `cutoff_ms`. A row like that is a leftover, not a viewer: an
    /// unknown age is never hidden, so it would stay in the list forever.
    /// Owners and moderators keep their offline rows on purpose and are
    /// never leftovers.
    #[must_use]
    pub fn unheartbeated_before(&self, cutoff_ms: i64) -> Vec<String> {
        let cutoff = from_unix_millis(cutoff_ms);
        self.participants
            .iter()
            .filter(|(_, p)| {
                p.role == Role::Guest && p.presence.updated_at == 0 && p.connected_at < cutoff
            })
            .map(|(uid, _)| uid.clone())
            .collect()
    }

    /// Apply `participant:update {paused?, loading?, error?, currentTimeMs?}`
    /// from its decoded [`ParticipantUpdateMessage`]. Provided fields patch;
    /// `error: null`/`""` clears. `currentTimeMs` must be finite and `>= 0`.
    pub fn apply_participant_update(
        &mut self,
        user_id: &str,
        msg: &ParticipantUpdateMessage,
        now_ms: i64,
    ) -> Result<(), PresenceError> {
        let participant = self
            .participants
            .get_mut(user_id)
            .ok_or(PresenceError::InvalidPayload)?;
        if let Some(paused) = msg.paused {
            participant.presence.paused = paused;
        }
        if let Some(loading) = msg.loading {
            // A stall is timed from the heartbeat that first reports it; a repeated
            // `loading: true` keeps the original start.
            if !loading {
                participant.presence.loading_since_ms = 0;
            } else if !participant.presence.loading {
                participant.presence.loading_since_ms = now_ms;
            }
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
        self.updated_at = from_unix_millis(now_ms);
        Ok(())
    }

    /// Apply `seek:preview {active, targetMs?}` from its decoded
    /// [`SeekPreviewMessage`]: `active: true` sets `playback.seekPreview`
    /// (requires finite `targetMs` in `0..=1 day`); `active: false` clears it.
    /// The playback anchor never moves.
    pub fn apply_seek_preview(
        &mut self,
        user_id: &str,
        msg: &SeekPreviewMessage,
        now_ms: i64,
    ) -> Result<(), PresenceError> {
        if !self.participants.contains_key(user_id) {
            return Err(PresenceError::InvalidPayload);
        }
        if !msg.active {
            self.playback.seek_preview = None;
            self.updated_at = from_unix_millis(now_ms);
            return Ok(());
        }
        let target = msg.target_ms.ok_or(PresenceError::InvalidPayload)?;
        if !target.is_finite() || target < 0.0 || target > MAX_POSITION_MS {
            return Err(PresenceError::InvalidPayload);
        }
        self.playback.seek_preview = Some(SeekPreview {
            user_id: user_id.to_owned(),
            target_ms: target,
            active: true,
            updated_at: now_ms,
        });
        self.updated_at = from_unix_millis(now_ms);
        Ok(())
    }

    /// Apply `viewer:media:preferences {itemId, streamId?, textTrackId?}` from
    /// its decoded [`ViewerMediaPreferencesMessage`] to the sender's per-item
    /// map (at least one of the two keys required; `null` clears that key).
    /// `itemId` must exist in the playlist. Keeps at most
    /// [`MAX_VIEWER_PREFERENCES`] items, evicting the oldest `updatedAt` first.
    pub fn apply_viewer_preferences(
        &mut self,
        user_id: &str,
        msg: &ViewerMediaPreferencesMessage,
        now_ms: i64,
    ) -> Result<(), PresenceError> {
        let item_id = msg
            .item_id
            .as_deref()
            .map(bounded_id)
            .ok_or(PresenceError::InvalidPayload)??;
        if !self.playlist.iter().any(|item| item.id == item_id) {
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
        let audio = msg
            .audio_track_id
            .as_ref()
            .map(|opt| opt.as_deref().map(bounded_id).transpose())
            .transpose()?;
        if stream.is_none() && track.is_none() && audio.is_none() {
            return Err(PresenceError::InvalidPayload);
        }
        let participant = self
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
        if let Some(audio) = audio {
            entry.audio_track_id = audio;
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
        self.updated_at = from_unix_millis(now_ms);
        Ok(())
    }
}
