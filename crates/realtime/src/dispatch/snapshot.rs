//! `room:snapshot` projection.
//!
//! The snapshot serializes the room state through a public projection: the
//! room-security block goes through
//! [`bakawatch_schema::shared::room::security::RoomSecurityPublic`]'s `From` impl so
//! `joinPasswordHash` / `joinPasswordSalt` never leave the server, and the
//! action log uses the T13 newest-first helper
//! ([`RoomState::action_log_snapshot`](bakawatch_schema::room::RoomState::action_log_snapshot)).

use bakawatch_schema::room::RoomState;
use bakawatch_schema::ws::ServerMessage;

// Build the `room:snapshot` S2C event for `state`.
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
pub fn build_snapshot_message(state: &RoomState, youtube_iframe_default: bool) -> ServerMessage {
    ServerMessage::room_snapshot(
        state,
        youtube_iframe_default,
        bakawatch_store::repos::rooms::is_permanent(state),
    )
}
