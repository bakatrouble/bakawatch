//! Persisted room state record and pure state helpers.
//!
//! Mirrors the stored `room:{id}:state` JSON. All wire names are camelCase
//! via `serde(rename_all)`. Ownership transfer itself lives in
//! [`crate::room::rules::ownership`]; the helpers here never change owner fields.

use crate::instant::from_unix_millis;
use crate::room::{ActionLogEntry, Participant, RoomState};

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

impl RoomState {
    /// Insert or replace a participant. Never touches owner fields. Someone
    /// joined, so the room is not empty (joining clears `empty_since`).
    pub fn add_participant(&mut self, user_id: &str, participant: Participant, now_ms: i64) {
        self.participants.insert(user_id.to_owned(), participant);
        self.empty_since = None;
        self.updated_at = from_unix_millis(now_ms);
    }
}

impl RoomState {
    /// Remove a participant. The persisted owner is left unchanged: ownership moves only via transfer.
    /// When the last participant leaves, the room becomes empty (leaving stamps `empty_since`).
    pub fn remove_participant(&mut self, user_id: &str, now_ms: i64) -> Option<Participant> {
        let removed = self.participants.remove(user_id);
        self.playback.pointers.remove(user_id);
        if removed.is_some() {
            if self.participants.is_empty() {
                self.empty_since = Some(from_unix_millis(now_ms));
            }
            self.updated_at = from_unix_millis(now_ms);
        }
        removed
    }
}

impl RoomState {
    /// Push an action-log entry, dropping the oldest beyond `limit` (`0` keeps the log empty).
    pub fn append_action_log(&mut self, entry: ActionLogEntry, limit: usize) {
        self.action_log.push(entry);
        let excess = self.action_log.len().saturating_sub(limit);
        if excess > 0 {
            self.action_log.drain(..excess);
        }
    }
}
