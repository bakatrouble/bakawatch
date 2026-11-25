//! WS dispatch: `room:join` + room fan-out.
//!
//! [`join`] validates `room:join` and builds its S2C events,
//! [`snapshot`] projects the snapshot, [`s2c`] adds the remaining S2C
//! constructors (`room:admission:changed`,
//! `session:capabilities` with `viewerToken`, `room:deleted`), and [`router`]
//! maps message types to handlers. This module adds the shared pieces: the
//! `presence:batch` cadence helper, the `room:control` change rule, and the
//! S2C envelope constructors. Callers publish the returned values through the
//! `ws` `Fanout` broadcast wrapper so every socket in the
//! room receives `room:*` and `presence:batch` events (in-process fan-out,
//! no Valkey pub/sub). [`store_join`] runs the join flow against
//! the store for the production transport.
//!
//! S2C events not yet emitted on a timer (later tickets): `room:snapshot`
//! structure ticks (~100 ms), `local-media:*` relay/P2P signaling,
//! `playlist:*` preview/import results (T10–T12), and `room:deleted` emission
//! itself (T25; the message constructor and the socket close live here).

pub mod join;
pub mod join_core;
pub mod router;
pub mod s2c;
pub mod snapshot;
pub mod store_join;

pub use join::{
    JoinPayload, JoinReject, SessionKind, capabilities_event, control_event, parse_join_payload,
    rejected_event, resolve_caller,
};
pub use router::{
    HandlerId, INVALID_PAYLOAD_CODE, RATE_LIMITED_CODE, RouteOutcome, Router, error_event,
};
pub use snapshot::build_snapshot_value;

use serde_json::Value;

use bakawatch_schema::shared::{PresenceBatchMessage, PresenceEntry};

/// `presence:batch` cadence in millis (~250 ms clocks).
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

// `presence:batch` S2C envelope. Entries are per-user clocks plus
// `localPlayback` state; callers build them from presence data.
//
/// @channel /api/ws
/// Receive the room presence batch.
/// One entry per participant; stale entries dim, missing ones drop.
/// @tag presence
/// @receive PresenceBatch: $PresenceBatchMessage
/// @openapi message PresenceBatch
/// name: presence:batch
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
