//! `room:slug:set` handler tests: owner upgrade, refusals, and the
//! old-slug/new-slug resolution contract (Fake backend).

use std::collections::HashMap;

use serde_json::json;
use tokio::sync::broadcast;

use super::*;
use crate::realtime::admission::SiteRole;
use crate::realtime::dispatch::join::SessionKind;
use crate::realtime::state::{OwnerKind, create_room_state};
use crate::ws::{FanoutEvent, dispatch_inbound_envelope};

fn owner_sock(room: &str, user_id: &str) -> SocketState {
    let mut sock = SocketState::new(1);
    sock.rooms.insert(room.to_owned());
    sock.user_id = Some(user_id.to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Owner;
    sock.caller = Some(Caller::Account {
        user_id: user_id.to_owned(),
        site_role: SiteRole::User,
    });
    sock
}

fn anon_owner_sock(room: &str, user_id: &str) -> SocketState {
    let mut sock = owner_sock(room, user_id);
    sock.caller = Some(Caller::Anonymous {
        user_id: user_id.to_owned(),
        user_secret: "secret".to_owned(),
    });
    sock
}

/// Seed one user-owned room; returns its slug. `temp` rooms use a
/// random petname slug (temporary); the rest are custom (permanent).
async fn seed_room(state: &WsState, slug: &str, owner: &str, temp: bool) {
    let mut room = create_room_state(slug, owner, OwnerKind::User, 100);
    room.permanent = !temp;
    if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock().await.rooms.insert(slug.to_owned(), room);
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

fn snapshots(events: &[FanoutEvent]) -> Vec<&Value> {
    events
        .iter()
        .map(|e| &e.value)
        .filter(|v| v["type"].as_str() == Some("room:snapshot"))
        .collect()
}

async fn nack_code(
    state: &WsState,
    sock: &mut SocketState,
    msg_type: &str,
    fields: Value,
) -> Option<String> {
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let ok =
        dispatch_inbound_envelope(state, &out_tx, sock, &None, envelope(msg_type, fields)).await;
    assert!(ok, "the nack itself sends fine");
    let reply = out_rx.try_recv().expect("sender gets the nack");
    let event: Value = serde_json::from_str(reply.to_text().expect("text")).expect("json");
    assert_eq!(event["type"], "room:error");
    event["payload"]["code"].as_str().map(str::to_owned)
}

fn temp_slug() -> String {
    crate::realtime::slugs::generate_random_slug()
}

#[tokio::test]
async fn owner_upgrade_moves_and_marks_permanent() {
    let state = WsState::new();
    let old = temp_slug();
    seed_room(&state, &old, "owner-1", true).await;
    state.registry().join(&old, 1).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock(&old, "owner-1");

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:slug:set",
            json!({"roomId": old, "slug": "my-new-room"}),
        ),
    )
    .await;
    assert!(ok);
    // The record moved and is permanent; the old slug is gone.
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert!(!guard.rooms.contains_key(&old), "old slug stops resolving");
        let moved = guard.rooms.get("my-new-room").expect("new slug resolves");
        assert_eq!(moved.room_id, "my-new-room");
        assert!(moved.permanent, "upgrade marks the room permanent");
        assert_eq!(moved.owner_id, "owner-1");
    } else {
        panic!("tests run on the fake backend");
    }
    // Snapshot + admission fan out on the new id.
    let events = drain(&mut rx);
    let snaps = snapshots(&events);
    assert_eq!(snaps.len(), 1, "exactly one snapshot");
    assert_eq!(snaps[0]["roomId"], "my-new-room");
    assert_eq!(snaps[0]["payload"]["roomId"], "my-new-room");
    assert!(
        events
            .iter()
            .any(|e| e.value["type"] == "room:admission:changed")
    );
    // The sender's membership follows the move.
    assert!(!sock.rooms.contains(&old));
    assert!(sock.rooms.contains("my-new-room"));
    assert!(state.registry().is_empty(&old).await);
    assert_eq!(state.registry().member_count("my-new-room").await, 1);
}

#[tokio::test]
async fn anonymous_owner_is_refused_and_changes_nothing() {
    let state = WsState::new();
    let old = temp_slug();
    seed_room(&state, &old, "anon-1", true).await;
    // The anonymous owner holds the room (owner role) but has no account.
    if let RoomBackend::Fake(fake) = state.backend() {
        let mut guard = fake.lock().await;
        let room = guard.rooms.get_mut(&old).expect("room");
        room.owner_kind = OwnerKind::Anonymous;
        room.owner_id = "anon-1".to_owned();
    }
    let mut rx = state.subscribe();
    let mut sock = anon_owner_sock(&old, "anon-1");

    let code = nack_code(
        &state,
        &mut sock,
        "room:slug:set",
        json!({"roomId": old, "slug": "my-new-room"}),
    )
    .await;
    assert_eq!(code.as_deref(), Some("unauthorized"));
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert!(
            guard.rooms.contains_key(&old),
            "refused upgrade keeps the room"
        );
        assert!(!guard.rooms.contains_key("my-new-room"));
        assert!(!guard.rooms[&old].permanent);
    }
    assert!(
        drain(&mut rx).is_empty(),
        "refused upgrade fans out nothing"
    );
}

#[tokio::test]
async fn non_owner_is_refused_and_changes_nothing() {
    let state = WsState::new();
    seed_room(&state, "owned-room", "owner-1", false).await;
    let mut rx = state.subscribe();
    // An account that does not own the room, even with the owner role
    // on this socket, cannot upgrade it.
    let mut sock = owner_sock("owned-room", "intruder-9");

    let code = nack_code(
        &state,
        &mut sock,
        "room:slug:set",
        json!({"roomId": "owned-room", "slug": "stolen-room"}),
    )
    .await;
    assert_eq!(code.as_deref(), Some("unauthorized"));
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert!(guard.rooms.contains_key("owned-room"));
        assert!(!guard.rooms.contains_key("stolen-room"));
    }
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn taken_slug_is_refused_and_changes_nothing() {
    let state = WsState::new();
    let old = temp_slug();
    seed_room(&state, &old, "owner-1", true).await;
    seed_room(&state, "taken-room", "owner-2", false).await;
    let mut rx = state.subscribe();
    let mut sock = owner_sock(&old, "owner-1");

    // Case-insensitive: the registered slug is lowercase, the request
    // is not.
    let code = nack_code(
        &state,
        &mut sock,
        "room:slug:set",
        json!({"roomId": old, "slug": "Taken-Room"}),
    )
    .await;
    assert_eq!(code.as_deref(), Some("slug_taken"));
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert!(guard.rooms.contains_key(&old), "source untouched");
        assert!(guard.rooms.contains_key("taken-room"), "target untouched");
        assert!(!guard.rooms[&old].permanent, "still temporary");
    }
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn invalid_slug_is_refused() {
    let state = WsState::new();
    let old = temp_slug();
    seed_room(&state, &old, "owner-1", true).await;
    let mut sock = owner_sock(&old, "owner-1");

    for slug in [json!("has space"), json!("api"), json!("")] {
        let code = nack_code(
            &state,
            &mut sock,
            "room:slug:set",
            json!({"roomId": old, "slug": slug}),
        )
        .await;
        // Blank is bad input; the rest fail the custom-slug rules.
        let want = if slug == json!("") {
            "invalid_payload"
        } else {
            "slug_invalid"
        };
        assert_eq!(code.as_deref(), Some(want), "{slug}");
    }
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert!(guard.rooms.contains_key(&old));
        assert_eq!(guard.rooms.len(), 1);
    }
}

#[tokio::test]
async fn same_slug_is_a_no_op_success() {
    let state = WsState::new();
    let old = temp_slug();
    seed_room(&state, &old, "owner-1", true).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock(&old, "owner-1");

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope("room:slug:set", json!({"roomId": old, "slug": old})),
    )
    .await;
    assert!(ok);
    // Success (the snapshot resolves the pending send) but nothing
    // moves and the room stays temporary.
    assert_eq!(snapshots(&drain(&mut rx)).len(), 1);
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        let room = guard.rooms.get(&old).expect("room stays");
        assert!(!room.permanent, "same-slug set is not an upgrade");
    }
}

#[tokio::test]
async fn unknown_room_nacks_not_found() {
    let state = WsState::new();
    let mut sock = owner_sock("missing-room", "owner-1");
    let code = nack_code(
        &state,
        &mut sock,
        "room:slug:set",
        json!({"roomId": "missing-room", "slug": "my-new-room"}),
    )
    .await;
    assert_eq!(code.as_deref(), Some("room_not_found"));
}

#[tokio::test]
async fn old_slug_stops_resolving_but_new_answers() {
    let state = WsState::new();
    let old = temp_slug();
    seed_room(&state, &old, "owner-1", true).await;
    state.registry().join(&old, 1).await;
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock(&old, "owner-1");
    dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:slug:set",
            json!({"roomId": old, "slug": "my-new-room"}),
        ),
    )
    .await;

    // A room op against the old slug nacks `room_not_found`...
    let code = nack_code(
        &state,
        &mut sock,
        "room:password:set",
        json!({"roomId": old, "password": "s3cret"}),
    )
    .await;
    assert_eq!(code.as_deref(), Some("room_not_found"));
    // ... while the new slug answers: a display-name change lands and
    // fans out a snapshot carrying the new room id.
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:display-name:set",
            json!({"roomId": "my-new-room", "displayName": "Lounge"}),
        ),
    )
    .await;
    assert!(ok);
    assert_eq!(snapshots(&drain(&mut rx)).len(), 1);
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert_eq!(
            guard
                .rooms
                .get("my-new-room")
                .expect("new slug")
                .display_name
                .as_deref(),
            Some("Lounge")
        );
    } else {
        panic!("tests run on the fake backend");
    }
}
