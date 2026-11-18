//! Dispatch tests for `participant:role:update` (`PLAN.md` §2.4).
//!
//! These run the full path through [`dispatch_inbound_envelope`]: the router
//! gate first, then the room-security handler with persistence on the fake
//! backend, and the `room:snapshot` + `room:admission:changed` fan-out.

use std::collections::HashMap;

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use super::inbound::{InboundEnvelope, SocketState};
use super::{FanoutEvent, RoomBackend, WsState, dispatch_inbound_envelope};
use crate::realtime::dispatch::join::SessionKind;
use crate::realtime::state::{OwnerKind, Participant, Role, add_participant, create_room_state};

fn owner_sock() -> SocketState {
    let mut sock = SocketState::new(1);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("owner-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Owner;
    sock
}

fn guest_sock() -> SocketState {
    let mut sock = SocketState::new(2);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("guest-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Guest;
    sock
}

/// One owner-held room with a guest participant; the persisted owner is
/// `owner-1`, matching [`owner_sock`].
async fn seed_room(state: &WsState) {
    let mut room = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    add_participant(
        &mut room,
        "owner-1",
        Participant::new(Role::Owner, 100),
        100,
    );
    add_participant(
        &mut room,
        "guest-1",
        Participant::new(Role::Guest, 101),
        101,
    );
    if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock().await.rooms.insert("room-1".to_owned(), room);
    } else {
        panic!("tests run on the fake backend");
    }
}

fn envelope(msg_type: &str, fields: Value) -> InboundEnvelope {
    InboundEnvelope {
        msg_type: msg_type.to_owned(),
        request_id: None,
        source_user_id: None,
        fields: fields
            .as_object()
            .expect("object fields")
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<HashMap<String, Value>>(),
    }
}

fn drain(rx: &mut broadcast::Receiver<FanoutEvent>) -> Vec<FanoutEvent> {
    let mut out = Vec::new();
    while let Ok(event) = rx.try_recv() {
        out.push(event);
    }
    out
}

fn nack_code(reply: axum::extract::ws::Message) -> String {
    let text = reply.to_text().expect("text frame");
    let event: Value = serde_json::from_str(text).expect("error event");
    assert_eq!(event["type"], "room:error");
    event["payload"]["code"].as_str().expect("code").to_owned()
}

async fn persisted_role(state: &WsState, user_id: &str) -> Role {
    if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock()
            .await
            .rooms
            .get("room-1")
            .expect("room")
            .participants
            .get(user_id)
            .expect("participant")
            .role
    } else {
        panic!("tests run on the fake backend");
    }
}

#[tokio::test]
async fn owner_promotes_guest_to_moderator() {
    let state = WsState::new();
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "participant:role:update",
            json!({"roomId": "room-1", "userId": "guest-1", "role": "moderator"}),
        ),
    )
    .await;
    assert!(ok);
    assert!(
        out_rx.try_recv().is_err(),
        "success answers nothing directly"
    );
    assert_eq!(persisted_role(&state, "guest-1").await, Role::Moderator);
    let events = drain(&mut rx);
    let snapshots: Vec<_> = events
        .iter()
        .filter(|e| e.value["type"] == "room:snapshot")
        .collect();
    assert_eq!(snapshots.len(), 1, "new role fans out in the snapshot");
    assert_eq!(
        snapshots[0].value["payload"]["participants"]["guest-1"]["role"],
        "moderator"
    );
    assert!(
        events
            .iter()
            .any(|e| e.value["type"] == "room:admission:changed"),
        "same broadcast pair as the other security ops"
    );
}

#[tokio::test]
async fn room_id_falls_back_to_joined_room() {
    let state = WsState::new();
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "participant:role:update",
            json!({"userId": "guest-1", "role": "moderator"}),
        ),
    )
    .await;
    assert!(ok);
    assert_eq!(persisted_role(&state, "guest-1").await, Role::Moderator);
    assert!(
        drain(&mut rx)
            .iter()
            .any(|e| e.value["type"] == "room:snapshot")
    );
}

#[tokio::test]
async fn guest_role_update_nacks_unauthorized_without_fanout() {
    let state = WsState::new();
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = guest_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "participant:role:update",
            json!({"roomId": "room-1", "userId": "guest-1", "role": "moderator"}),
        ),
    )
    .await;
    assert!(ok, "the nack itself sends fine");
    assert_eq!(nack_code(out_rx.try_recv().expect("nack")), "unauthorized");
    assert!(
        drain(&mut rx).is_empty(),
        "rejected change fans out nothing"
    );
    assert_eq!(persisted_role(&state, "guest-1").await, Role::Guest);
}

#[tokio::test]
async fn owner_cannot_demote_self() {
    let state = WsState::new();
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "participant:role:update",
            json!({"roomId": "room-1", "userId": "owner-1", "role": "guest"}),
        ),
    )
    .await;
    assert!(ok, "the nack itself sends fine");
    assert_eq!(
        nack_code(out_rx.try_recv().expect("nack")),
        "cannot_change_owner"
    );
    assert!(
        drain(&mut rx).is_empty(),
        "rejected change fans out nothing"
    );
    assert_eq!(persisted_role(&state, "owner-1").await, Role::Owner);
}

#[tokio::test]
async fn unknown_target_nacks_target_not_in_room() {
    let state = WsState::new();
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "participant:role:update",
            json!({"roomId": "room-1", "userId": "nobody", "role": "moderator"}),
        ),
    )
    .await;
    assert!(ok, "the nack itself sends fine");
    assert_eq!(
        nack_code(out_rx.try_recv().expect("nack")),
        "target_not_in_room"
    );
    assert!(
        drain(&mut rx).is_empty(),
        "rejected change fans out nothing"
    );
}

#[tokio::test]
async fn unknown_role_value_nacks_invalid_payload() {
    let state = WsState::new();
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    for fields in [
        json!({"roomId": "room-1", "userId": "guest-1", "role": "superadmin"}),
        json!({"roomId": "room-1", "userId": "guest-1"}),
        json!({"roomId": "room-1", "role": "moderator"}),
        json!({"roomId": "room-1", "userId": "  ", "role": "moderator"}),
    ] {
        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope("participant:role:update", fields),
        )
        .await;
        assert!(ok, "the nack itself sends fine");
        assert_eq!(
            nack_code(out_rx.try_recv().expect("nack")),
            "invalid_payload"
        );
    }
    assert!(
        drain(&mut rx).is_empty(),
        "rejected change fans out nothing"
    );
    assert_eq!(persisted_role(&state, "guest-1").await, Role::Guest);
}
