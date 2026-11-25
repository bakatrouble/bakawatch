//! Dispatch tests for `participant:update`, `seek:preview`, and
//! `viewer:media:preferences`.
//!
//! These run the full path through [`dispatch_inbound_envelope`]: the router
//! gate and buckets first, then the presence handlers with persistence on
//! the fake backend. `participant:update` fans out `presence:batch`,
//! `seek:preview` fans out `room:control` without moving the anchor, and
//! `viewer:media:preferences` answers nothing directly.

use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use super::SocketState;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::ws::ClientMessage;

use super::dispatch_inbound_envelope;
use crate::WsState;
use bakawatch_realtime::dispatch::join::SessionKind;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, PlaylistItem, Role};

pub(super) fn owner_sock() -> SocketState {
    let mut sock = SocketState::new(1);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("owner-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Owner;
    sock
}

fn mod_sock() -> SocketState {
    let mut sock = SocketState::new(2);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("mod-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Moderator;
    sock
}

fn loner_sock() -> SocketState {
    let mut sock = SocketState::new(3);
    sock.user_id = Some("owner-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Owner;
    sock
}

/// One owner-held room with a moderator and two playlist items.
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
        "mod-1",
        Participant::new(Role::Moderator, 101),
        101,
    );
    for id in ["item-1", "item-2"] {
        room.playlist.push(PlaylistItem {
            id: id.to_owned(),
            ..Default::default()
        });
    }
    state
        .hub()
        .store()
        .live
        .put_state(&room)
        .await
        .expect("seed room");
}

pub(super) fn envelope(msg_type: &str, fields: Value) -> ClientMessage {
    let mut value = fields;
    value
        .as_object_mut()
        .expect("object fields")
        .insert("type".to_owned(), Value::String(msg_type.to_owned()));
    serde_json::from_value(value).expect("valid test message")
}

pub(super) fn drain(rx: &mut broadcast::Receiver<FanoutEvent>) -> Vec<FanoutEvent> {
    let mut out = Vec::new();
    while let Ok(event) = rx.try_recv() {
        out.push(event);
    }
    out
}

pub(super) fn nack_code(reply: &axum::extract::ws::Message) -> String {
    let text = reply.to_text().expect("text frame");
    let event: Value = serde_json::from_str(text).expect("error event");
    assert_eq!(event["type"], "room:error");
    event["payload"]["code"].as_str().expect("code").to_owned()
}

async fn persisted_presence(state: &WsState, user_id: &str) -> Value {
    let room = state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room");
    let participant = room.participants.get(user_id).expect("participant");
    serde_json::to_value(&participant.presence).expect("presence json")
}

pub(super) async fn test_state() -> WsState {
    WsState::new(bakawatch_realtime::hub::RoomHub::new(
        bakawatch_store::test_helpers::live_store().await,
    ))
}

#[tokio::test]
async fn participant_update_stored_and_broadcast_as_presence_batch() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = mod_sock();

    let ok = Box::pin(dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "participant:update",
            json!({"roomId": "room-1", "paused": false, "loading": true, "currentTimeMs": 1234.0}),
        ),
    ))
    .await;
    assert!(ok);
    assert!(
        out_rx.try_recv().is_err(),
        "success answers nothing directly"
    );
    let presence = persisted_presence(&state, "mod-1").await;
    assert!(!presence["paused"].as_bool().expect("paused"));
    assert!(presence["loading"].as_bool().expect("loading"));
    assert_eq!(presence["currentTimeMs"], 1234.0);
    let events = drain(&mut rx);
    assert_eq!(events.len(), 1, "heartbeat fans out exactly one batch");
    assert_eq!(events[0].value["type"], "presence:batch");
    let entries = events[0].value["payload"]["entries"]
        .as_array()
        .expect("entries array")
        .clone();
    let entry = entries
        .iter()
        .find(|e| e["userId"] == "mod-1")
        .expect("sender entry");
    assert_eq!(entry["presence"]["currentTimeMs"], 1234.0);
    assert_eq!(entry["presence"]["loading"], true);
}

#[tokio::test]
async fn seek_preview_sets_clears_and_leaves_anchor_alone() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();
    let anchor = state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room")
        .playback
        .timeline_anchor_ms;

    let ok = Box::pin(dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "seek:preview",
            json!({"roomId": "room-1", "targetMs": 5000.0, "active": true}),
        ),
    ))
    .await;
    assert!(ok);
    let events = drain(&mut rx);
    assert_eq!(events.len(), 1, "preview fans out exactly one control");
    assert_eq!(events[0].value["type"], "room:control");
    assert_eq!(
        events[0].value["payload"]["position"]["playback"]["seekPreview"]["targetMs"],
        5000.0
    );
    assert_eq!(
        events[0].value["payload"]["position"]["playback"]["seekPreview"]["userId"],
        "owner-1"
    );

    let ok = Box::pin(dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope("seek:preview", json!({"roomId": "room-1", "active": false})),
    ))
    .await;
    assert!(ok);
    let events = drain(&mut rx);
    assert_eq!(events.len(), 1, "clear fans out exactly one control");
    assert!(
        events[0].value["payload"]["position"]["playback"]
            .get("seekPreview")
            .is_none()
    );
    let now = state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room");
    assert_eq!(
        now.playback.timeline_anchor_ms, anchor,
        "previews never move the anchor"
    );
}

#[tokio::test]
async fn seek_preview_bad_target_nacks_invalid_payload() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    for fields in [
        json!({"roomId": "room-1", "active": true}),
        json!({"roomId": "room-1", "active": true, "targetMs": -5.0}),
        json!({"roomId": "room-1", "active": true, "targetMs": 86_400_000.0 + 1.0}),
    ] {
        let ok = Box::pin(dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope("seek:preview", fields),
        ))
        .await;
        assert!(ok, "the nack itself sends fine");
        assert_eq!(
            nack_code(&out_rx.try_recv().expect("nack")),
            "invalid_payload"
        );
    }
    assert!(
        drain(&mut rx).is_empty(),
        "rejected preview fans out nothing"
    );
}

#[tokio::test]
async fn viewer_preferences_stored_per_item_and_bounded() {
    let state = test_state().await;
    seed_room(&state).await;
    // Grow the playlist to 51 items so the 50-item bound can trip.
    let mut room = state
        .hub()
        .store()
        .live
        .get_state("room-1")
        .await
        .expect("read")
        .expect("room");
    for index in 3..=51 {
        room.playlist.push(PlaylistItem {
            id: format!("item-{index}"),
            ..Default::default()
        });
    }
    state
        .hub()
        .store()
        .live
        .put_state(&room)
        .await
        .expect("seed playlist");
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    for index in 1..=51 {
        let ok = Box::pin(dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "viewer:media:preferences",
                json!({"roomId": "room-1", "itemId": format!("item-{index}"), "streamId": "s1"}),
            ),
        ))
        .await;
        assert!(ok);
    }
    let presence = persisted_presence(&state, "owner-1").await;
    let prefs = presence["preferences"]
        .as_object()
        .expect("preferences map");
    assert_eq!(prefs.len(), 50, "preferences stay bounded at 50");
    assert!(prefs.contains_key("item-51"), "latest write always kept");
    assert!(
        drain(&mut rx).is_empty(),
        "preference writes fan out nothing"
    );
}

#[tokio::test]
async fn viewer_preferences_unknown_item_nacks_invalid_payload() {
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
            "viewer:media:preferences",
            json!({"roomId": "room-1", "itemId": "missing", "streamId": "s1"}),
        ),
    ))
    .await;
    assert!(ok, "the nack itself sends fine");
    assert_eq!(
        nack_code(&out_rx.try_recv().expect("nack")),
        "invalid_payload"
    );
    assert!(drain(&mut rx).is_empty(), "rejected write fans out nothing");
}

#[tokio::test]
async fn not_joined_rejected_without_fanout() {
    let state = test_state().await;
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = loner_sock();

    for (msg_type, fields) in [
        ("participant:update", json!({"paused": true})),
        ("seek:preview", json!({"active": false})),
        (
            "viewer:media:preferences",
            json!({"itemId": "item-1", "streamId": "s1"}),
        ),
    ] {
        let ok = Box::pin(dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(msg_type, fields),
        ))
        .await;
        assert!(ok, "the nack itself sends fine");
        assert_eq!(
            nack_code(&out_rx.try_recv().expect("nack")),
            "invalid_payload"
        );
    }
    assert!(
        drain(&mut rx).is_empty(),
        "not-joined writes fan out nothing"
    );
}
