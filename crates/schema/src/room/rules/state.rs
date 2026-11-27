//! Persisted room state record and pure state helpers.
//!
//! Mirrors the stored `room:{id}:state` JSON. All wire names are camelCase
//! via `serde(rename_all)`. Owner changes live in
//! [`crate::room::rules::ownership`] and the role edit in the security rules.

use crate::instant::from_unix_millis;
use crate::room::{ActionLogEntry, Participant, Role, RoomState};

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

    /// A participant's socket left. Guests are dropped; owners and moderators
    /// keep their durable role as an [`Participant::offline`] entry, so the
    /// role survives until it is edited. The room becomes empty when no
    /// connected participant remains (leaving stamps `empty_since`).
    /// Returns the entry as it was before the departure.
    pub fn remove_participant(&mut self, user_id: &str, now_ms: i64) -> Option<Participant> {
        let before = self.participants.get(user_id)?.clone();
        if before.role == Role::Guest {
            self.participants.remove(user_id);
        } else {
            self.participants
                .insert(user_id.to_owned(), Participant::offline(before.role));
        }
        self.after_participant_removed(user_id, now_ms);
        Some(before)
    }

    /// Drop a participant entirely, its durable role included (a kick). The
    /// empty-room rule is the same as [`Self::remove_participant`]. Returns
    /// the entry that was removed.
    pub fn forget_participant(&mut self, user_id: &str, now_ms: i64) -> Option<Participant> {
        let removed = self.participants.remove(user_id)?;
        self.after_participant_removed(user_id, now_ms);
        Some(removed)
    }

    fn after_participant_removed(&mut self, user_id: &str, now_ms: i64) {
        self.playback.pointers.remove(user_id);
        if !self.has_connected_participants() {
            self.empty_since = Some(from_unix_millis(now_ms));
        }
        self.updated_at = from_unix_millis(now_ms);
    }

    /// `true` while at least one participant has a socket.
    #[must_use]
    pub fn has_connected_participants(&self) -> bool {
        self.participants.values().any(Participant::is_connected)
    }

    /// Push an action-log entry, dropping the oldest beyond `limit` (`0` keeps the log empty).
    pub fn append_action_log(&mut self, entry: ActionLogEntry, limit: usize) {
        self.action_log.push(entry);
        let excess = self.action_log.len().saturating_sub(limit);
        if excess > 0 {
            self.action_log.drain(..excess);
        }
    }
}
