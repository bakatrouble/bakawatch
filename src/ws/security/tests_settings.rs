//! Room-security transport tests: iframe pinning, display names, and role
//! changes. Helpers live in [`super::tests`].

use serde_json::json;

use super::tests::{drain, envelope, guest_sock, moderator_sock, owner_sock, seed_room};
use super::*;
use crate::ws::dispatch_inbound_envelope;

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
