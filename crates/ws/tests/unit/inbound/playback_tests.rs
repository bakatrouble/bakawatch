//! Dispatch tests for play/pause coalescing: a command that changes nothing
//! publishes nothing to the room and answers only the sender with the current
//! `room:control`; a real transition fans out `room:control` + `room:snapshot`.

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::ws::ClientMessage;
use bakawatch_ws::inbound::SocketState;

use bakawatch_realtime::dispatch::join::SessionKind;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, PlaylistItem, Role};
use bakawatch_ws::WsState;
use bakawatch_ws::inbound::dispatch_inbound_envelope;

fn owner_sock() -> SocketState {
    let mut sock = SocketState::new(1);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("owner-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Owner;
    sock
}

/// One owner-held, playing room with one playlist item (rooms start paused).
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
    room.playback.paused = false;
    room.playlist.push(PlaylistItem {
        id: "item-1".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        ..Default::default()
    });
    state
        .hub()
        .store()
        .live
        .put_state(&room)
        .await
        .expect("seed room");
}

fn envelope(msg_type: &str, fields: Value) -> ClientMessage {
    let mut value = fields;
    value
        .as_object_mut()
        .expect("object fields")
        .insert("type".to_owned(), Value::String(msg_type.to_owned()));
    serde_json::from_value(value).expect("valid test message")
}

fn drain(rx: &mut broadcast::Receiver<FanoutEvent>) -> Vec<FanoutEvent> {
    let mut out = Vec::new();
    while let Ok(event) = rx.try_recv() {
        out.push(event);
    }
    out
}

async fn test_state() -> WsState {
    WsState::new(bakawatch_realtime::hub::RoomHub::new(
        bakawatch_store::test_helpers::live_store().await,
    ))
}

async fn send(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg_type: &str,
) -> bool {
    Box::pin(dispatch_inbound_envelope(
        state,
        out_tx,
        sock,
        &None,
        envelope(msg_type, json!({"roomId": "room-1"})),
    ))
    .await
}

#[tokio::test]
async fn pause_then_repeat_pause_publishes_once_and_answers_sender_on_repeat() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    assert!(send(&state, &out_tx, &mut sock, "playback:pause").await);
    let events = drain(&mut rx);
    let types: Vec<&str> = events
        .iter()
        .map(|event| event.value["type"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(types, vec!["room:control", "room:snapshot"]);
    assert!(out_rx.try_recv().is_err(), "a real change answers nothing");

    assert!(send(&state, &out_tx, &mut sock, "playback:pause").await);
    assert!(drain(&mut rx).is_empty(), "a no-op publishes nothing");
    let reply = out_rx
        .try_recv()
        .expect("the sender gets the current control");
    let frame: Value = serde_json::from_str(reply.to_text().expect("text frame")).expect("json");
    assert_eq!(frame["type"], "room:control");
    assert_eq!(frame["payload"]["position"]["playback"]["paused"], true);
}

#[tokio::test]
async fn play_while_playing_publishes_nothing_and_answers_sender() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    assert!(send(&state, &out_tx, &mut sock, "playback:play").await);
    assert!(drain(&mut rx).is_empty(), "a no-op publishes nothing");
    let reply = out_rx
        .try_recv()
        .expect("the sender gets the current control");
    let frame: Value = serde_json::from_str(reply.to_text().expect("text frame")).expect("json");
    assert_eq!(frame["type"], "room:control");
    assert_eq!(frame["payload"]["position"]["playback"]["paused"], false);
}
