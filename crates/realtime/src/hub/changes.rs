//! Room-change publishes: what a socket sees after a room state changed
//! through an HTTP route rather than a socket command.

use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;

use super::RoomHub;
use crate::dispatch::s2c::admission_changed_event;
use crate::dispatch::snapshot::build_snapshot_value;

/// Fan out the room's snapshot and its admission change to every socket.
pub fn publish_room_changed(hub: &RoomHub, room: &str, state: &RoomState) {
    let youtube_default = hub.serve_config().youtube_iframe_default;
    hub.fanout().publish(FanoutEvent::room(
        room,
        build_snapshot_value(state, youtube_default),
    ));
    hub.fanout()
        .publish(FanoutEvent::room(room, admission_changed_event(state)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::state::add_participant;
    use bakawatch_schema::room::create_room_state;
    use bakawatch_schema::room::{OwnerKind, Participant, Role};

    #[tokio::test]
    async fn publish_carries_snapshot_and_admission() {
        let hub = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
        let mut rx = hub.subscribe();
        let mut saved = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        add_participant(
            &mut saved,
            "owner-1",
            Participant::new(Role::Owner, 100),
            100,
        );
        publish_room_changed(&hub, "room-1", &saved);
        let mut events = Vec::new();
        while let Ok(event) = rx.try_recv() {
            events.push(event.value);
        }
        assert_eq!(events.len(), 2, "snapshot plus admission_changed");
        assert_eq!(events[0]["type"], "room:snapshot");
        assert_eq!(events[1]["type"], "room:admission:changed");
    }
}
