//! Fan-out order for a kick: the target's `room:kicked` notice goes out
//! before the room-wide snapshot and presence batch.

use axum::http::StatusCode;
use serde_json::json;

use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::ws::ServerMessage;

use super::common::*;

#[tokio::test]
async fn kick_notifies_the_target_then_the_room() {
    let f = fixture().await;
    let hub = RoomHub::new(f.store.clone());
    let mut rx = hub.subscribe();
    let (status, _) = kick(
        app_with_hub(f.store.clone(), &f.sessions, hub),
        "room-1",
        &f.guest.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    let kicked = events
        .iter()
        .position(|event| event.value.message_type() == "room:kicked")
        .expect("room:kicked published");
    let notice = &events[kicked];
    assert_eq!(notice.room_id.as_deref(), Some("room-1"));
    assert_eq!(notice.target_user_id.as_deref(), Some(f.guest.1.as_str()));
    let ServerMessage::RoomKicked(removed) = &notice.value else {
        panic!("expected room:kicked");
    };
    assert_eq!(removed.payload.room_id, "room-1");
    // The room-wide snapshot and presence batch come after the notice, so
    // the removed socket has already left the room when they go out.
    for kind in ["room:snapshot", "presence:batch"] {
        let position = events
            .iter()
            .position(|event| event.value.message_type() == kind)
            .unwrap_or_else(|| panic!("{kind} published"));
        assert!(position > kicked, "{kind} comes after room:kicked");
        assert!(events[position].target_user_id.is_none());
    }
    let batch = events
        .iter()
        .find(|event| event.value.message_type() == "presence:batch")
        .expect("batch");
    let ServerMessage::PresenceBatch(batch) = &batch.value else {
        panic!("expected presence:batch");
    };
    let ids: Vec<&str> = batch
        .payload
        .entries
        .iter()
        .map(|entry| entry.user_id.as_str())
        .collect();
    assert!(!ids.contains(&f.guest.1.as_str()));
}
