//! Persisted room state record and pure state helpers.
//!
//! Mirrors the stored `room:{id}:state` JSON. All wire names are camelCase
//! via `serde(rename_all)`. Ownership transfer itself lives in
//! [`crate::room::ownership`]; the helpers here never change owner fields.

use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::{ActionLogEntry, Participant, RoomState};

/// Current unix time in millis, passed explicitly into the pure helpers by their callers.
#[allow(
    clippy::cast_possible_truncation,
    reason = "clamped to i64 range before the cast; `as` saturates"
)]
#[must_use]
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
    state.empty_since = None;
    state.updated_at = from_unix_millis(now_ms);
}

/// Remove a participant. The persisted owner is left unchanged: ownership moves only via transfer.
/// When the last participant leaves, the room becomes empty (leaving stamps `empty_since_ms`).
pub fn remove_participant(
    state: &mut RoomState,
    user_id: &str,
    now_ms: i64,
) -> Option<Participant> {
    let removed = state.participants.remove(user_id);
    state.playback.pointers.remove(user_id);
    if removed.is_some() {
        if state.participants.is_empty() {
            state.empty_since = Some(from_unix_millis(now_ms));
        }
        state.updated_at = from_unix_millis(now_ms);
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
