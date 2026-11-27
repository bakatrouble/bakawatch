//! Shared pointers (`cursor:point`): one ephemeral marker per viewer on the
//! video, kept in `playback.pointers`. Like the seek preview it never moves
//! the anchor and never bumps the revision; unlike it, several viewers may
//! hold a marker at once.

use crate::instant::from_unix_millis;
use std::collections::HashMap;

use crate::room::{CursorPointer, RoomState};
use crate::shared::CursorPointMessage;

use super::PresenceError;

/// A pointer not refreshed within this many ms is dropped.
pub const CURSOR_POINT_TTL_MS: i64 = 3_000;

/// Drop every pointer older than [`CURSOR_POINT_TTL_MS`] at `now_ms`.
fn prune_stale(pointers: &mut HashMap<String, CursorPointer>, now_ms: i64) {
    pointers.retain(|_, pointer| now_ms.saturating_sub(pointer.updated_at) <= CURSOR_POINT_TTL_MS);
}

fn in_unit_range(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

impl RoomState {
    /// Apply `cursor:point {active, x?, y?}` from its decoded
    /// [`CursorPointMessage`]. `active: true` sets the sender's marker (both
    /// `x` and `y` finite and in `0..=1`); `active: false` clears only the
    /// sender's marker. Either way the stale pointers of other viewers are
    /// pruned. A non-participant sender is rejected.
    pub fn apply_cursor_point(
        &mut self,
        user_id: &str,
        msg: &CursorPointMessage,
        now_ms: i64,
    ) -> Result<(), PresenceError> {
        if !self.participants.contains_key(user_id) {
            return Err(PresenceError::InvalidPayload);
        }
        let pointers = &mut self.playback.pointers;
        if msg.active {
            let (x, y) = match (msg.x, msg.y) {
                (Some(x), Some(y)) if in_unit_range(x) && in_unit_range(y) => (x, y),
                _ => return Err(PresenceError::InvalidPayload),
            };
            pointers.insert(
                user_id.to_owned(),
                CursorPointer {
                    x,
                    y,
                    updated_at: now_ms,
                },
            );
        } else {
            pointers.remove(user_id);
        }
        prune_stale(pointers, now_ms);
        self.updated_at = from_unix_millis(now_ms);
        Ok(())
    }
}
