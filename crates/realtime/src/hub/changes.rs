//! Room-change publishes: what a socket sees after a room state changed
//! through an HTTP route rather than a socket command.

use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;

use super::RoomHub;
use crate::dispatch::s2c::admission_changed_event;
use crate::dispatch::snapshot::build_snapshot_message;

/// Fan out the room's snapshot and its admission change to every socket.
pub fn publish_room_changed(hub: &RoomHub, room: &str, state: &RoomState) {
    let youtube_default = hub.serve_config().youtube_iframe_default;
    hub.fanout().publish(FanoutEvent::room(
        room,
        build_snapshot_message(state, youtube_default),
    ));
    hub.fanout()
        .publish(FanoutEvent::room(room, admission_changed_event(state)));
}
