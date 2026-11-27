//! Owner-driven role edits: the promote fan-out, the owner's own entry,
//! and the action-log/capabilities pair.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::action_detail::{ActionLogDetail, StoredActionLogDetail};
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::test_helpers::live_store;

use super::common::*;

#[tokio::test]
async fn owner_promotes_guest_and_fans_out_snapshot_and_admission() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let hub = RoomHub::new(store.clone());
    let mut rx = hub.subscribe();
    let (status, body) = put_role(
        app_with_hub(store.clone(), &sessions, hub),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");
    assert_eq!(body["participants"][&guest_uid]["role"], "moderator");
    assert_eq!(
        read_room(&store, "room-1").await.participants[&guest_uid].role,
        Role::Moderator
    );
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event.value);
    }
    assert_eq!(
        events.len(),
        3,
        "snapshot, admission_changed, and the target's capabilities"
    );
    assert_eq!(events[0].message_type(), "room:snapshot");
    let ServerMessage::RoomSnapshot(snapshot) = &events[0] else {
        panic!("expected room:snapshot");
    };
    assert_eq!(
        snapshot.payload.participants[&guest_uid].role,
        Role::Moderator
    );
    assert_eq!(events[1].message_type(), "room:admission:changed");
    assert_eq!(events[2].message_type(), "session:capabilities");
}

#[tokio::test]
async fn owner_cannot_change_their_own_entry() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        &owner_uid,
        json!({ "role": "guest" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "cannot_change_owner");
    assert_eq!(
        read_room(&store, "room-1").await.participants[&owner_uid].role,
        Role::Owner
    );
}

#[tokio::test]
async fn role_change_is_logged_and_sent_to_the_target_as_capabilities() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let hub = RoomHub::new(store.clone());
    let mut rx = hub.subscribe();
    let (status, _) = put_role(
        app_with_hub(store.clone(), &sessions, hub),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let stored = read_room(&store, "room-1").await;
    let entry = stored.action_log.last().expect("role change logged");
    assert_eq!(entry.action, "participant.role");
    assert_eq!(entry.actor_id.as_deref(), Some(owner_uid.as_str()));
    let Some(StoredActionLogDetail::Known(ActionLogDetail::ParticipantRole(detail))) =
        &entry.detail
    else {
        panic!("role change logs a typed detail");
    };
    assert_eq!(detail.target_id, guest_uid);
    assert_eq!(detail.role, Role::Moderator);

    let mut capabilities = None;
    while let Ok(event) = rx.try_recv() {
        if event.value.message_type() == "session:capabilities" {
            capabilities = Some(event);
        }
    }
    let capabilities = capabilities.expect("capabilities sent to the target");
    assert_eq!(capabilities.room_id.as_deref(), Some("room-1"));
    assert_eq!(
        capabilities.target_user_id.as_deref(),
        Some(guest_uid.as_str())
    );
    let ServerMessage::SessionCapabilities(capabilities) = &capabilities.value else {
        panic!("expected session:capabilities");
    };
    assert_eq!(capabilities.payload.role, Role::Moderator);
    assert!(capabilities.payload.can_mutate);
}
