//! WS dispatch: `room:join` + room fan-out (`PLAN.md` §2.3, §2.7, T09).
//!
//! [`join`] validates `room:join` and builds its S2C events,
//! [`snapshot`] projects the snapshot, [`s2c`] adds the remaining S2C
//! constructors (`room:admission:changed`,
//! `session:capabilities` with `viewerToken`, `room:deleted`), and [`router`]
//! maps message types to handlers. This module adds the shared pieces: the
//! `presence:batch` cadence helper, the `room:control` change rule, and the
//! S2C envelope constructors. Callers publish the returned values through the
//! `ws` [`Fanout`](crate::ws::Fanout) broadcast wrapper so every socket in the
//! room receives `room:*` and `presence:batch` events (in-process fan-out,
//! no Valkey pub/sub per §1). [`store_join`] runs the same flow against
//! Valkey for the production transport; [`flow`] mirrors it on [`FakeStore`](flow::FakeStore)
//! for tests.
//!
//! S2C events not yet emitted on a timer (later tickets): `room:snapshot`
//! structure ticks (~100 ms), `local-media:*` relay/P2P signaling,
//! `playlist:*` preview/import results (T10–T12), and `room:deleted` emission
//! itself (T25; the message constructor and the socket close live here).

// SYNC-223: the whole fake join flow (`FakeStore`, `handle_join_fake` and
// their private helpers) is behind `test-helpers` so release builds never
// contain it. Integration tests enable the feature via dev-dependencies;
// unit tests see it through `cfg(test)`.
#[cfg(any(test, feature = "test-helpers"))]
pub mod flow;
pub mod join;
pub mod router;
pub mod s2c;
pub mod snapshot;
pub mod store_join;

#[cfg(any(test, feature = "test-helpers"))]
pub use flow::{FakeStore, handle_join_fake};
pub use join::{
    JoinPayload, JoinReject, SessionKind, capabilities_event, control_event, parse_join_payload,
    rejected_event, resolve_caller,
};
pub use router::{
    HandlerId, INVALID_PAYLOAD_CODE, RATE_LIMITED_CODE, RouteOutcome, Router, error_event,
};
pub use snapshot::build_snapshot_value;

use serde_json::Value;

use bakasync_domain::snapshot::{PresenceBatchMessage, PresenceEntry};

/// `presence:batch` cadence in millis (§2.3: ~250 ms clocks).
pub const PRESENCE_BATCH_INTERVAL_MS: i64 = 250;

/// Whether a `presence:batch` is due. Pure over a fake-able clock: `None`
/// (never emitted) always emits; otherwise `now - last >= 250 ms`.
/// A backwards clock emits nothing until time catches up.
#[must_use]
pub fn should_emit_presence_batch(now_ms: i64, last_emit_ms: Option<i64>) -> bool {
    match last_emit_ms {
        None => true,
        Some(last) => now_ms.saturating_sub(last) >= PRESENCE_BATCH_INTERVAL_MS,
    }
}

/// `presence:batch` S2C envelope. Entries are per-user clocks plus
/// `localPlayback` state; callers build them from presence data.
#[must_use]
pub fn presence_batch_event(room_id: &str, entries: Vec<PresenceEntry>) -> Value {
    serde_json::to_value(PresenceBatchMessage::new(room_id, entries)).unwrap_or(Value::Null)
}

/// `room:control` is emitted on change: callers compare the room's
/// `structural_revision` after a mutation and fan out
/// [`control_event`] only when it moved.
#[must_use]
pub fn control_changed(before_revision: u64, after_revision: u64) -> bool {
    before_revision != after_revision
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_cadence_with_fake_clock() {
        // First tick always emits.
        assert!(should_emit_presence_batch(1_000, None));
        // Inside the window: silent.
        assert!(!should_emit_presence_batch(1_000, Some(1_000)));
        assert!(!should_emit_presence_batch(1_249, Some(1_000)));
        // At and past the cadence: emit.
        assert!(should_emit_presence_batch(1_250, Some(1_000)));
        assert!(should_emit_presence_batch(9_999, Some(1_000)));
        // Backwards clock: silent.
        assert!(!should_emit_presence_batch(500, Some(1_000)));
    }

    #[test]
    fn presence_batch_envelope_shape() {
        use crate::realtime::presence::PresenceFields;
        use crate::realtime::state::Role;
        use bakasync_domain::snapshot::PresenceEntry;
        let entry = PresenceEntry {
            user_id: "u1".to_owned(),
            role: Role::Guest,
            username: None,
            avatar_style: None,
            connected_at: 10,
            presence: PresenceFields {
                paused: false,
                loading: false,
                error: None,
                current_time_ms: 0.0,
                updated_at: 10,
                preferences: std::collections::HashMap::default(),
            },
        };
        let event = presence_batch_event("room-1", vec![entry]);
        assert_eq!(event["type"], "presence:batch");
        assert_eq!(event["roomId"], "room-1");
        assert_eq!(event["payload"]["entries"][0]["userId"], "u1");
    }

    #[test]
    fn control_emits_only_on_revision_change() {
        assert!(!control_changed(7, 7));
        assert!(control_changed(7, 8));
    }
}
