//! Dispatch tests for `cursor:point`: the full path through
//! [`dispatch_inbound_envelope`] (router gate and bucket first, then the
//! handler). A point fans out `room:control` carrying the pointer and never
//! moves the anchor; a guest may point. The burst denial is proven on the
//! router with a fake clock (`realtime` dispatch router tests), not here.

use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::common::{drain, envelope, nack_code, owner_sock, test_state};
use bakawatch_realtime::dispatch::join::SessionKind;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_schema::shared::RoomControlPayload;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_ws::WsState;
use bakawatch_ws::inbound::SocketState;
use bakawatch_ws::inbound::dispatch_inbound_envelope;

fn guest_sock() -> SocketState {
    let mut sock = SocketState::new(4);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("guest-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Guest;
    sock
}

/// One room with an owner and a guest, no playlist.
async fn seed_room(state: &WsState) {
    let mut room = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    add_participant(
        &mut room,
        "owner-1",
        Participant::new(
            Role::Owner,
            bakawatch_schema::instant::from_unix_millis(100),
        ),
        100,
    );
    add_participant(
        &mut room,
        "guest-1",
        Participant::new(
            Role::Guest,
            bakawatch_schema::instant::from_unix_millis(101),
        ),
        101,
    );
    state
        .hub()
        .store()
        .live
        .put_state(&room)
        .await
        .expect("seed room");
}

async fn stored_pointers(state: &WsState) -> Value {
    let room = state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room");
    serde_json::to_value(&room.playback.pointers).expect("pointers json")
}

async fn anchor(state: &WsState) -> i64 {
    state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room")
        .playback
        .timeline_anchor_ms
}

#[tokio::test]
async fn point_fans_out_room_control_and_keeps_the_anchor() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();
    let before = anchor(&state).await;

    let ok = Box::pin(dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "cursor:point",
            json!({"roomId": "room-1", "active": true, "x": 0.25, "y": 0.75}),
        ),
    ))
    .await;
    assert!(ok);
    let events = drain(&mut rx);
    assert_eq!(events.len(), 1, "one point fans out exactly one control");
    assert_eq!(events[0].value.message_type(), "room:control");
    let ServerMessage::RoomControl(control) = &events[0].value else {
        panic!("expected room:control");
    };
    let RoomControlPayload::Playback(payload) = &control.payload else {
        panic!("expected the playback shape");
    };
    let pointer = payload
        .position
        .playback
        .pointers
        .get("owner-1")
        .expect("pointer");
    assert_eq!(pointer.x, 0.25);
    assert_eq!(pointer.y, 0.75);
    assert_eq!(
        anchor(&state).await,
        before,
        "pointing never moves the anchor"
    );
}

#[tokio::test]
async fn guest_may_point_and_clear_only_their_own_marker() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut owner = owner_sock();
    let mut guest = guest_sock();

    for (sock, fields) in [
        (
            &mut owner,
            json!({"roomId": "room-1", "active": true, "x": 0.1, "y": 0.1}),
        ),
        (
            &mut guest,
            json!({"roomId": "room-1", "active": true, "x": 0.9, "y": 0.9}),
        ),
    ] {
        let ok = Box::pin(dispatch_inbound_envelope(
            &state,
            &out_tx,
            sock,
            &None,
            envelope("cursor:point", fields),
        ))
        .await;
        assert!(ok, "guest and owner both pass the gate");
    }
    drain(&mut rx);
    let pointers = stored_pointers(&state).await;
    assert_eq!(pointers["guest-1"]["x"], 0.9);
    assert_eq!(pointers["owner-1"]["x"], 0.1);

    let ok = Box::pin(dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut guest,
        &None,
        envelope("cursor:point", json!({"roomId": "room-1", "active": false})),
    ))
    .await;
    assert!(ok);
    let pointers = stored_pointers(&state).await;
    assert!(pointers.get("guest-1").is_none());
    assert_eq!(pointers["owner-1"]["x"], 0.1);
}

#[tokio::test]
async fn out_of_range_point_nacks_invalid_payload_without_fanout() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = Box::pin(dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "cursor:point",
            json!({"roomId": "room-1", "active": true, "x": 1.5, "y": 0.5}),
        ),
    ))
    .await;
    assert!(ok, "a nack is answered, not a transport failure");
    let reply = out_rx.recv().await.expect("nack sent");
    assert_eq!(nack_code(&reply), "invalid_payload");
    assert!(drain(&mut rx).is_empty());
    assert_eq!(stored_pointers(&state).await, json!({}));
}
