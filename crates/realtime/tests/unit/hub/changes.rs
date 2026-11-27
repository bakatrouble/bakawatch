use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::hub::changes::*;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::instant::from_unix_millis;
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
        Participant::new(Role::Owner, from_unix_millis(100)),
        100,
    );
    publish_room_changed(&hub, "room-1", &saved);
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event.value);
    }
    assert_eq!(events.len(), 2, "snapshot plus admission_changed");
    assert_eq!(events[0].message_type(), "room:snapshot");
    assert_eq!(events[1].message_type(), "room:admission:changed");
}
