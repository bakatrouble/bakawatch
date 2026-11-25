//! `room:snapshot` projection.
//!
//! The snapshot serializes the room state through a public projection: the
//! room-security block goes through
//! [`bakawatch_schema::room::public_projection`] so
//! `joinPasswordHash` / `joinPasswordSalt` never leave the server, and the
//! action log uses the T13 newest-first helper
//! ([`bakawatch_schema::room::action_log_newest_first`]).

use serde_json::Value;

use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::RoomSnapshotMessage;
use bakawatch_schema::shared::room::snapshot::snapshot_payload;

// Build the `room:snapshot` S2C envelope for `state`.
//
// Shape: `{type: "room:snapshot", roomId, payload: {...}}`. The payload
// carries the public security view (no hash/salt), the effective YouTube
// IFrame value (room override over `youtube_iframe_default`),
// the display name (null when unset), the permanence flag,
// and the action log newest-first. Unknown future state fields
// ride along via the normal struct serialization of the whitelisted fields
// below.
//
/// @channel /api/ws
/// Receive the full room snapshot.
/// Sent on join and after every mutation; the client replaces its state.
/// @tag room
/// @receive RoomSnapshot: $RoomSnapshotMessage
/// @openapi message RoomSnapshot
/// name: room:snapshot
#[must_use]
pub fn build_snapshot_value(state: &RoomState, youtube_iframe_default: bool) -> Value {
    serde_json::to_value(RoomSnapshotMessage::new(
        state.room_id.clone(),
        snapshot_payload(
            state,
            youtube_iframe_default,
            bakawatch_store::slugs::is_permanent(state),
        ),
    ))
    .unwrap_or(Value::Null)
}
