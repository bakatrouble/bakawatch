//! Persisted room state record and pure state helpers.
//!
//! Mirrors the stored `room:{id}:state` JSON. All wire names are camelCase
//! via `serde(rename_all)`. Ownership transfer itself lives in
//! [`crate::ownership`]; the helpers here never change owner fields.

use bakasync_schema::room::{ActionLogEntry, Participant, RoomState};

/// Effective permanence: the stored flag, or a
/// custom (non-random-petname) slug. Records stored before the flag parse
/// it as `false`, so custom-slug rooms stay permanent without a rewrite;
/// only random-shaped slugs rely on the flag.
#[must_use]
pub fn is_permanent(state: &RoomState) -> bool {
    state.permanent || !crate::slugs::looks_like_random_slug(&state.room_id)
}

/// Current unix time in millis, passed explicitly into the pure helpers by their callers.
#[allow(clippy::cast_possible_truncation)]
#[must_use] // clamped to i64 range before the cast; `as` saturates.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
}

/// Insert or replace a participant. Never touches owner fields. Someone
/// joined, so the room is not empty (joining clears `empty_since_ms`).
pub fn add_participant(
    state: &mut RoomState,
    user_id: &str,
    participant: Participant,
    now_ms: i64,
) {
    state.participants.insert(user_id.to_owned(), participant);
    state.empty_since_ms = None;
    state.updated_at = now_ms;
}

/// Remove a participant. The persisted owner is left unchanged: ownership moves only via transfer.
/// When the last participant leaves, the room becomes empty (leaving stamps `empty_since_ms`).
pub fn remove_participant(
    state: &mut RoomState,
    user_id: &str,
    now_ms: i64,
) -> Option<Participant> {
    let removed = state.participants.remove(user_id);
    if removed.is_some() {
        if state.participants.is_empty() {
            state.empty_since_ms = Some(now_ms);
        }
        state.updated_at = now_ms;
    }
    removed
}

/// Push an action-log entry, dropping the oldest beyond `limit` (`0` keeps the log empty).
pub fn append_action_log(state: &mut RoomState, entry: ActionLogEntry, limit: usize) {
    state.action_log.push(entry);
    let excess = state.action_log.len().saturating_sub(limit);
    if excess > 0 {
        state.action_log.drain(..excess);
    }
}

/// Full state rides the pub/sub message only up to this JSON size;
/// bigger rooms publish the revision alone and subscribers fetch with one GET.
pub const STATE_PUBLISH_MAX_BYTES: usize = 64 * 1024;

/// Encode a room-state pub/sub payload for `room:{id}:state`:
/// `{"revision": N, "state": {...} | null}`. The state is inline when its
/// JSON fits [`STATE_PUBLISH_MAX_BYTES`], otherwise `null` (revision only).
/// Pure: this lives here so storage can publish without depending on realtime.
#[must_use]
pub fn state_publish_payload(state: &RoomState) -> String {
    let json = serde_json::to_string(state).unwrap_or_default();
    if json.len() <= STATE_PUBLISH_MAX_BYTES && !json.is_empty() {
        format!(r#"{{"revision":{},"state":{json}}}"#, state.revision)
    } else {
        format!(r#"{{"revision":{},"state":null}}"#, state.revision)
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
