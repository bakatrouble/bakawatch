use std::collections::HashMap;

use serde_json::json;
use tokio::sync::broadcast;

use super::*;
use crate::realtime::dispatch::join::SessionKind;
use crate::realtime::state::{OwnerKind, Participant, add_participant, create_room_state};
use crate::ws::{FanoutEvent, dispatch_inbound_envelope};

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

fn moderator_sock() -> SocketState {
    let mut sock = SocketState::new(3);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("mod-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Moderator;
    sock
}

/// Seed one owner-held room; returns its `admissionVersion`.
async fn seed_room(state: &WsState) -> u64 {
    let mut room = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    add_participant(
        &mut room,
        "owner-1",
        Participant::new(Role::Owner, 100),
        100,
    );
    let version = room.room_security.admission_version;
    if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock().await.rooms.insert("room-1".to_owned(), room);
    } else {
        panic!("tests run on the fake backend");
    }
    version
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

fn admission_events(events: &[FanoutEvent]) -> Vec<&Value> {
    events
        .iter()
        .map(|e| &e.value)
        .filter(|v| v["type"].as_str() == Some("room:admission:changed"))
        .collect()
}

#[tokio::test]
async fn password_set_emits_one_admission_changed_with_new_version() {
    let state = WsState::new();
    let before = seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:password:set",
            json!({"roomId": "room-1", "password": "s3cret-pw"}),
        ),
    )
    .await;
    assert!(ok);
    let events = drain(&mut rx);
    let changed = admission_events(&events);
    assert_eq!(changed.len(), 1, "exactly one admission notice");
    assert_eq!(changed[0]["payload"]["admissionVersion"], before + 1);
    assert_eq!(changed[0]["payload"]["joinPasswordEnabled"], true);
}

#[tokio::test]
async fn password_clear_emits_one_admission_changed_with_new_version() {
    let state = WsState::new();
    seed_room(&state).await;
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();
    // Set first so the clear flips state; drop its fan-out.
    let mut rx = state.subscribe();
    dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:password:set",
            json!({"roomId": "room-1", "password": "s3cret-pw"}),
        ),
    )
    .await;
    let version_after_set = if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock()
            .await
            .rooms
            .get("room-1")
            .expect("room")
            .room_security
            .admission_version
    } else {
        panic!("tests run on the fake backend");
    };
    drain(&mut rx);

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope("room:password:clear", json!({"roomId": "room-1"})),
    )
    .await;
    assert!(ok);
    let events = drain(&mut rx);
    let changed = admission_events(&events);
    assert_eq!(changed.len(), 1, "exactly one admission notice");
    assert_eq!(
        changed[0]["payload"]["admissionVersion"],
        version_after_set + 1
    );
    assert_eq!(changed[0]["payload"]["joinPasswordEnabled"], false);
}

#[tokio::test]
async fn default_role_change_emits_one_admission_changed_with_new_version() {
    let state = WsState::new();
    let before = seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:default-role:set",
            json!({"roomId": "room-1", "role": "moderator"}),
        ),
    )
    .await;
    assert!(ok);
    let events = drain(&mut rx);
    let changed = admission_events(&events);
    assert_eq!(changed.len(), 1, "exactly one admission notice");
    assert_eq!(changed[0]["payload"]["admissionVersion"], before + 1);
    assert_eq!(changed[0]["payload"]["defaultJoinRole"], "moderator");
}

#[tokio::test]
async fn youtube_iframe_set_updates_snapshot_effective() {
    use crate::realtime::state::youtube_iframe_effective;

    let state = WsState::new();
    seed_room(&state).await;
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:youtube-iframe:set",
            json!({"roomId": "room-1", "enabled": true}),
        ),
    )
    .await;
    assert!(ok);
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        let room = guard.rooms.get("room-1").expect("room");
        assert_eq!(room.youtube_iframe, Some(true));
        assert!(youtube_iframe_effective(room, false));
    } else {
        panic!("tests run on the fake backend");
    }
    // Clearing (absent `enabled`) falls back to the server default, and
    // the snapshot fan-out carries both the effective value and the
    // override.
    let mut rx = state.subscribe();
    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope("room:youtube-iframe:set", json!({"roomId": "room-1"})),
    )
    .await;
    assert!(ok);
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        let room = guard.rooms.get("room-1").expect("room");
        assert_eq!(room.youtube_iframe, None);
        assert!(!youtube_iframe_effective(room, false));
    } else {
        panic!("tests run on the fake backend");
    }
    let events = drain(&mut rx);
    let snapshot = events
        .iter()
        .map(|e| &e.value)
        .find(|v| v["type"].as_str() == Some("room:snapshot"))
        .expect("snapshot fan-out");
    assert_eq!(snapshot["payload"]["youtubeIframe"], false);
    assert!(snapshot["payload"]["youtubeIframeOverride"].is_null());
}

#[tokio::test]
async fn youtube_iframe_set_rejects_bad_enabled() {
    let state = WsState::new();
    seed_room(&state).await;
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:youtube-iframe:set",
            json!({"roomId": "room-1", "enabled": "yes"}),
        ),
    )
    .await;
    assert!(ok, "the nack itself sends fine");
    let reply = out_rx.try_recv().expect("sender gets the nack");
    let text = reply.to_text().expect("text frame");
    let event: Value = serde_json::from_str(text).expect("error event");
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "invalid_payload");
}

#[tokio::test]
async fn youtube_iframe_set_by_non_owner_emits_nothing() {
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
            "room:youtube-iframe:set",
            json!({"roomId": "room-1", "enabled": true}),
        ),
    )
    .await;
    assert!(ok, "the nack itself sends fine");
    assert!(
        drain(&mut rx).is_empty(),
        "rejected change fans out nothing"
    );
    let reply = out_rx.try_recv().expect("sender gets the nack");
    let text = reply.to_text().expect("text frame");
    let event: Value = serde_json::from_str(text).expect("error event");
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "unauthorized");
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert_eq!(
            guard.rooms.get("room-1").expect("room").youtube_iframe,
            None
        );
    } else {
        panic!("tests run on the fake backend");
    }
}

#[tokio::test]
async fn display_name_set_trims_and_snapshot_carries_it() {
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
            "room:display-name:set",
            json!({"roomId": "room-1", "displayName": "  Lounge  "}),
        ),
    )
    .await;
    assert!(ok);
    // State stores the trimmed value.
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert_eq!(
            guard
                .rooms
                .get("room-1")
                .expect("room")
                .display_name
                .as_deref(),
            Some("Lounge")
        );
    } else {
        panic!("tests run on the fake backend");
    }
    // The snapshot fan-out carries displayName.
    let events = drain(&mut rx);
    let snapshot = events
        .iter()
        .map(|e| &e.value)
        .find(|v| v["type"].as_str() == Some("room:snapshot"))
        .expect("snapshot fan-out");
    assert_eq!(snapshot["payload"]["displayName"], "Lounge");

    // A blank name clears back to the slug (null on the wire).
    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:display-name:set",
            json!({"roomId": "room-1", "displayName": "   "}),
        ),
    )
    .await;
    assert!(ok);
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert_eq!(guard.rooms.get("room-1").expect("room").display_name, None);
    } else {
        panic!("tests run on the fake backend");
    }
    let events = drain(&mut rx);
    let snapshot = events
        .iter()
        .map(|e| &e.value)
        .find(|v| v["type"].as_str() == Some("room:snapshot"))
        .expect("snapshot fan-out");
    assert!(snapshot["payload"]["displayName"].is_null());
}

#[tokio::test]
async fn display_name_set_by_moderator_succeeds() {
    let state = WsState::new();
    seed_room(&state).await;
    let mut rx = state.subscribe();
    let (out_tx, _out_rx) = mpsc::channel(16);
    let mut sock = moderator_sock();

    let ok = dispatch_inbound_envelope(
        &state,
        &out_tx,
        &mut sock,
        &None,
        envelope(
            "room:display-name:set",
            json!({"roomId": "room-1", "displayName": "Mod Lounge"}),
        ),
    )
    .await;
    assert!(ok);
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert_eq!(
            guard
                .rooms
                .get("room-1")
                .expect("room")
                .display_name
                .as_deref(),
            Some("Mod Lounge")
        );
    } else {
        panic!("tests run on the fake backend");
    }
    assert!(
        drain(&mut rx)
            .iter()
            .any(|e| e.value["type"].as_str() == Some("room:snapshot")),
        "moderator change fans out a snapshot"
    );
}

#[tokio::test]
async fn display_name_set_by_guest_is_unauthorized_and_unchanged() {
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
            "room:display-name:set",
            json!({"roomId": "room-1", "displayName": "Hijack"}),
        ),
    )
    .await;
    assert!(ok, "the nack itself sends fine");
    assert!(
        drain(&mut rx).is_empty(),
        "rejected change fans out nothing"
    );
    let reply = out_rx.try_recv().expect("sender gets the nack");
    let text = reply.to_text().expect("text frame");
    let event: Value = serde_json::from_str(text).expect("error event");
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "unauthorized");
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert_eq!(
            guard.rooms.get("room-1").expect("room").display_name,
            None,
            "rejected change stores nothing"
        );
    } else {
        panic!("tests run on the fake backend");
    }
}

#[tokio::test]
async fn display_name_set_rejects_overlong_and_non_string() {
    let state = WsState::new();
    seed_room(&state).await;
    let (out_tx, mut out_rx) = mpsc::channel(16);
    let mut sock = owner_sock();

    for display_name in [json!("n".repeat(65)), json!(42)] {
        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:display-name:set",
                json!({"roomId": "room-1", "displayName": display_name}),
            ),
        )
        .await;
        assert!(ok, "the nack itself sends fine");
        let reply = out_rx.try_recv().expect("sender gets the nack");
        let text = reply.to_text().expect("text frame");
        let event: Value = serde_json::from_str(text).expect("error event");
        assert_eq!(event["type"], "room:error");
        assert_eq!(event["payload"]["code"], "invalid_payload");
    }
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        assert_eq!(
            guard.rooms.get("room-1").expect("room").display_name,
            None,
            "rejected change stores nothing"
        );
    } else {
        panic!("tests run on the fake backend");
    }
}

#[tokio::test]
async fn rejected_change_by_non_owner_emits_nothing() {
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
            "room:password:set",
            json!({"roomId": "room-1", "password": "nope"}),
        ),
    )
    .await;
    assert!(ok, "the nack itself sends fine");
    assert!(
        drain(&mut rx).is_empty(),
        "rejected change fans out nothing"
    );
    let reply = out_rx.try_recv().expect("sender gets the nack");
    let text = reply.to_text().expect("text frame");
    let event: Value = serde_json::from_str(text).expect("error event");
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "unauthorized");
}
