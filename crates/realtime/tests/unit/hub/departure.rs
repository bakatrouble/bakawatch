use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::rules::state::add_participant;
use bakawatch_schema::room::{OwnerKind, Participant, Role, create_room_state};
use bakawatch_schema::ws::ServerMessage;
use std::time::Duration;

#[tokio::test]
async fn departure_drops_the_row_keeps_owner_and_announces_the_batch() {
    let room = "departure-1";
    let hub = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
    let mut record = create_room_state(room, "owner-1", OwnerKind::User, 1_700_000_000_000);
    add_participant(
        &mut record,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(10)),
        1,
    );
    add_participant(
        &mut record,
        "guest-1",
        Participant::new(Role::Guest, from_unix_millis(20)),
        2,
    );
    hub.backend()
        .store()
        .live
        .put_state(&record)
        .await
        .expect("seed");
    let mut rx = hub.subscribe();

    hub.note_participants_left(&[(room.to_owned(), "guest-1".to_owned())])
        .await;

    let stored = hub
        .backend()
        .store()
        .live
        .get_state(room)
        .await
        .expect("read")
        .expect("room");
    assert!(!stored.participants.contains_key("guest-1"));
    assert!(stored.participants.contains_key("owner-1"));
    assert_eq!(stored.owner_id, "owner-1");

    let mut batch = None;
    for _ in 0..10 {
        match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
            Ok(Ok(event)) if event.value.message_type() == "presence:batch" => {
                batch = Some(event.value);
                break;
            }
            _ => {}
        }
    }
    let batch = batch.expect("presence:batch after departure");
    let ServerMessage::PresenceBatch(batch) = batch else {
        panic!("expected presence:batch");
    };
    let ids: Vec<&str> = batch
        .payload
        .entries
        .iter()
        .map(|entry| entry.user_id.as_str())
        .collect();
    assert_eq!(ids, ["owner-1"]);
}

#[tokio::test]
async fn departure_of_an_unknown_room_or_row_is_a_no_op() {
    let hub = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
    hub.note_participants_left(&[("departure-missing".to_owned(), "nobody".to_owned())])
        .await;
    assert!(
        hub.backend()
            .store()
            .live
            .get_state("departure-missing")
            .await
            .expect("read")
            .is_none()
    );
}

#[tokio::test]
async fn a_departure_keeps_the_row_when_the_user_rejoined_first() {
    // The disconnect built its departure list before the rejoin registered a
    // socket; the departure write then lands after the join's state write.
    let room = "departure-rejoin";
    let hub = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
    let mut record = create_room_state(room, "owner-1", OwnerKind::User, 1_700_000_000_000);
    add_participant(
        &mut record,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(10)),
        1,
    );
    add_participant(
        &mut record,
        "guest-1",
        Participant::new(Role::Guest, from_unix_millis(20)),
        2,
    );
    hub.backend()
        .store()
        .live
        .put_state(&record)
        .await
        .expect("seed");
    let socket = hub.registry().alloc_socket();
    hub.registry().join(room, socket, Some("guest-1")).await;

    hub.note_participants_left(&[(room.to_owned(), "guest-1".to_owned())])
        .await;

    let stored = hub
        .backend()
        .store()
        .live
        .get_state(room)
        .await
        .expect("read")
        .expect("room");
    assert!(stored.participants.contains_key("guest-1"));
}
