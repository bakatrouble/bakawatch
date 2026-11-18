//! Presence, seek-preview, and viewer-preference mutations (SYNC-94/95/96).
//!
//! Pure `apply_*` functions over [`RoomState`](super::state::RoomState): the transport persists
//! (CAS on live, direct on fake) and fans out. The gate restricts these to owner/moderator;
//! the WS buckets for `seek:preview` and `participant:update` run in the router. Every failure
//! nacks `invalid_payload` (`room_not_found` for unknown rooms at the call site).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::playback::MAX_POSITION_MS;
use super::state::RoomState;

/// Per-viewer per-item preference cap (oldest `updatedAt` evicted first).
pub const MAX_VIEWER_PREFERENCES: usize = 50;
/// Client error text cap, mirroring the old `errorMessageSchema` (300 chars).
pub const MAX_ERROR_LEN: usize = 300;
/// Preference/item id caps, mirroring the old `itemIdSchema` (1–128 chars).
pub const MAX_ID_LEN: usize = 128;

/// Live seek-bar probe on [`Playback`](super::state::Playback): set while dragging, cleared on release.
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

fn opt_bool(payload: &Value, field: &str) -> Result<Option<bool>, PresenceError> {
    match payload.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(PresenceError::InvalidPayload),
    }
}

fn opt_finite(payload: &Value, field: &str) -> Result<Option<f64>, PresenceError> {
    match payload.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or(PresenceError::InvalidPayload),
    }
}

fn bounded_id(value: &Value) -> Result<String, PresenceError> {
    let text = value.as_str().ok_or(PresenceError::InvalidPayload)?;
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ID_LEN {
        return Err(PresenceError::InvalidPayload);
    }
    Ok(trimmed.to_owned())
}

fn opt_id(payload: &Value, field: &str) -> Result<Option<Option<String>>, PresenceError> {
    match payload.get(field) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => Ok(Some(Some(bounded_id(v)?))),
    }
}

/// Apply `participant:update {paused?, loading?, error?, currentTimeMs?}` to
/// the sender's entry. Provided fields patch; `error: null`/`""` clears.
/// `currentTimeMs` must be finite and `>= 0`.
pub fn apply_participant_update(
    state: &mut RoomState,
    user_id: &str,
    payload: &Value,
    now_ms: i64,
) -> Result<(), PresenceError> {
    let participant = state
        .participants
        .get_mut(user_id)
        .ok_or(PresenceError::InvalidPayload)?;
    if let Some(paused) = opt_bool(payload, "paused")? {
        participant.presence.paused = paused;
    }
    if let Some(loading) = opt_bool(payload, "loading")? {
        participant.presence.loading = loading;
    }
    if let Some(current) = opt_finite(payload, "currentTimeMs")? {
        if current < 0.0 {
            return Err(PresenceError::InvalidPayload);
        }
        participant.presence.current_time_ms = current;
    }
    if let Some(error) = payload.get("error") {
        match error {
            Value::Null => participant.presence.error = None,
            Value::String(text) => {
                let trimmed = text.trim();
                if trimmed.len() > MAX_ERROR_LEN {
                    return Err(PresenceError::InvalidPayload);
                }
                participant.presence.error = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            }
            _ => return Err(PresenceError::InvalidPayload),
        }
    }
    participant.presence.updated_at = now_ms;
    state.updated_at = now_ms;
    Ok(())
}

/// Apply `seek:preview {active, targetMs?}`: `active: true` sets
/// `playback.seekPreview` (requires finite `targetMs` in `0..=1 day`);
/// `active: false` clears it. The playback anchor never moves.
pub fn apply_seek_preview(
    state: &mut RoomState,
    user_id: &str,
    payload: &Value,
    now_ms: i64,
) -> Result<(), PresenceError> {
    if !state.participants.contains_key(user_id) {
        return Err(PresenceError::InvalidPayload);
    }
    let active = payload
        .get("active")
        .and_then(Value::as_bool)
        .ok_or(PresenceError::InvalidPayload)?;
    if !active {
        state.playback.seek_preview = None;
        state.updated_at = now_ms;
        return Ok(());
    }
    let target = payload
        .get("targetMs")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .ok_or(PresenceError::InvalidPayload)?;
    if target < 0.0 || target > MAX_POSITION_MS {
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

/// Apply `viewer:media:preferences {itemId, streamId?, textTrackId?}` to the
/// sender's per-item map (at least one of the two keys required; `null`
/// clears that key). `itemId` must exist in the playlist. Keeps at most
/// [`MAX_VIEWER_PREFERENCES`] items, evicting the oldest `updatedAt` first.
pub fn apply_viewer_preferences(
    state: &mut RoomState,
    user_id: &str,
    payload: &Value,
    now_ms: i64,
) -> Result<(), PresenceError> {
    let item_id = payload
        .get("itemId")
        .map(bounded_id)
        .ok_or(PresenceError::InvalidPayload)??;
    if !state.playlist.iter().any(|item| item.id == item_id) {
        return Err(PresenceError::InvalidPayload);
    }
    let stream = opt_id(payload, "streamId")?;
    let track = opt_id(payload, "textTrackId")?;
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

/// One `presence:batch` entry: identity plus the live heartbeat the Users strip renders.
pub fn presence_entry(user_id: &str, state: &RoomState) -> Option<Value> {
    let participant = state.participants.get(user_id)?;
    Some(serde_json::json!({
        "userId": user_id,
        "role": participant.role,
        "username": participant.username,
        "connectedAt": participant.connected_at,
        "paused": participant.presence.paused,
        "loading": participant.presence.loading,
        "error": participant.presence.error,
        "currentTimeMs": participant.presence.current_time_ms,
        "updatedAt": participant.presence.updated_at,
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::realtime::state::{
        OwnerKind, Participant, Role, add_participant, create_room_state,
    };

    fn room() -> RoomState {
        let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        add_participant(
            &mut state,
            "owner-1",
            Participant::new(Role::Owner, 100),
            100,
        );
        state.playlist.push(crate::realtime::state::PlaylistItem {
            id: "item-1".to_owned(),
            ..Default::default()
        });
        state
    }

    #[test]
    fn presence_patch_updates_only_provided_fields() {
        let mut state = room();
        apply_participant_update(&mut state, "owner-1", &json!({"paused": true}), 200).unwrap();
        let presence = &state.participants["owner-1"].presence;
        assert!(presence.paused);
        assert!(!presence.loading);
        assert_eq!(presence.updated_at, 200);
        apply_participant_update(
            &mut state,
            "owner-1",
            &json!({"currentTimeMs": 12.5, "error": "boom"}),
            300,
        )
        .unwrap();
        let presence = &state.participants["owner-1"].presence;
        assert!(presence.paused, "unmentioned fields persist");
        assert_eq!(presence.current_time_ms, 12.5);
        assert_eq!(presence.error.as_deref(), Some("boom"));
        apply_participant_update(&mut state, "owner-1", &json!({"error": null}), 400).unwrap();
        assert_eq!(state.participants["owner-1"].presence.error, None);
    }

    #[test]
    fn presence_rejects_bad_numbers_and_strangers() {
        let mut state = room();
        for payload in [
            json!({"currentTimeMs": -1.0}),
            json!({"paused": "yes"}),
            json!({"error": 42}),
        ] {
            assert_eq!(
                apply_participant_update(&mut state, "owner-1", &payload, 200),
                Err(PresenceError::InvalidPayload)
            );
        }
        assert_eq!(
            apply_participant_update(&mut state, "ghost", &json!({"paused": true}), 200),
            Err(PresenceError::InvalidPayload)
        );
    }

    #[test]
    fn seek_preview_bounds_and_clear() {
        let mut state = room();
        let anchor = state.playback.timeline_anchor_ms;
        assert_eq!(
            apply_seek_preview(&mut state, "owner-1", &json!({"active": true}), 200),
            Err(PresenceError::InvalidPayload),
            "active without targetMs rejects"
        );
        for payload in [
            json!({"active": true, "targetMs": -1.0}),
            json!({"active": true, "targetMs": MAX_POSITION_MS + 1.0}),
            json!({}),
        ] {
            assert_eq!(
                apply_seek_preview(&mut state, "owner-1", &payload, 200),
                Err(PresenceError::InvalidPayload)
            );
        }
        apply_seek_preview(
            &mut state,
            "owner-1",
            &json!({"active": true, "targetMs": 5000.0}),
            200,
        )
        .unwrap();
        let preview = state.playback.seek_preview.as_ref().expect("set");
        assert_eq!(preview.user_id, "owner-1");
        assert_eq!(preview.target_ms, 5000.0);
        assert_eq!(
            state.playback.timeline_anchor_ms, anchor,
            "anchor never moves"
        );
        apply_seek_preview(&mut state, "owner-1", &json!({"active": false}), 300).unwrap();
        assert_eq!(state.playback.seek_preview, None);
    }

    #[test]
    fn viewer_preferences_bound_oldest_first() {
        let mut state = room();
        for index in 0..=MAX_VIEWER_PREFERENCES {
            state.playlist.push(crate::realtime::state::PlaylistItem {
                id: format!("item-{index}"),
                ..Default::default()
            });
        }
        for (tick, index) in (0..=MAX_VIEWER_PREFERENCES).enumerate() {
            apply_viewer_preferences(
                &mut state,
                "owner-1",
                &json!({"itemId": format!("item-{index}"), "streamId": "s1"}),
                1000 + tick as i64,
            )
            .unwrap();
        }
        let preferences = &state.participants["owner-1"].presence.preferences;
        assert_eq!(preferences.len(), MAX_VIEWER_PREFERENCES);
        assert!(!preferences.contains_key("item-0"), "oldest evicted");
        assert!(preferences.contains_key(&format!("item-{MAX_VIEWER_PREFERENCES}")));
        assert_eq!(
            apply_viewer_preferences(
                &mut state,
                "owner-1",
                &json!({"itemId": "missing", "streamId": "s1"}),
                9999
            ),
            Err(PresenceError::InvalidPayload)
        );
        assert_eq!(
            apply_viewer_preferences(&mut state, "owner-1", &json!({"itemId": "item-1"}), 9999),
            Err(PresenceError::InvalidPayload),
            "neither streamId nor textTrackId rejects"
        );
    }
}
