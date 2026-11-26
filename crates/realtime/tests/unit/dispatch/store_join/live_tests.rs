use serde_json::{Value, json};

use bakawatch_ratelimit::room::{ROOM_JOIN_CELLS, RoomLimits};
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::dispatch::store_join::*;
use bakawatch_realtime::identity::argon::set_join_password;
use bakawatch_realtime::room::store::room_state_update;

fn join_payload(room: Option<&str>, user: &str, password: Option<&str>) -> Value {
    let mut payload = json!({
        "userId": user,
        "userSecret": format!("{user}-secret"),
        "sessionKind": "room",
    });
    if let Some(room) = room {
        payload["roomId"] = json!(room);
    }
    if let Some(password) = password {
        payload["joinPassword"] = json!(password);
    }
    payload
}

/// Create a room as `owner` and set its join password. Returns the room id.
async fn room_with_password(store: &bakawatch_store::Store, password: &str) -> String {
    let config = WsConfig::test_config();
    let limits = RoomLimits::new();
    let created = handle_join_live(
        store,
        &join_payload(None, "live-owner", None),
        None,
        &limits,
        &config,
        2000,
    )
    .await;
    assert_eq!(created[0]["type"], "room:snapshot");
    let room_id = created[0]["roomId"].as_str().expect("room id").to_owned();
    room_state_update(store, &room_id, |state| {
        set_join_password(state, password, 3000)
    })
    .await
    .expect("set join password");
    room_id
}

fn rejected_reason(events: &[Value]) -> Option<&str> {
    assert_eq!(events.len(), 1, "one reply: {events:?}");
    if events[0]["type"] == "room:join:rejected" {
        events[0]["payload"]["reason"].as_str()
    } else {
        None
    }
}

#[tokio::test]
async fn live_join_creates_and_rejoins() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let config = WsConfig::test_config();
    let limits = RoomLimits::new();
    let slug = "t09-live-room";
    let payload = json!({
        "roomId": slug,
        "userId": "live-anon",
        "userSecret": "live-secret",
        "sessionKind": "room",
    });
    // Anonymous callers cannot claim custom slugs: expect the reject.
    let events = handle_join_live(&store, &payload, None, &limits, &config, 1000).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "room:join:rejected");
    assert_eq!(events[0]["payload"]["reason"], "custom_slug_requires_login");

    // Random creation succeeds and persists the room + identity hash.
    let create = json!({
        "userId": "live-anon",
        "userSecret": "live-secret",
        "sessionKind": "room",
    });
    let events = handle_join_live(&store, &create, None, &limits, &config, 2000).await;
    assert_eq!(events[0]["type"], "room:snapshot");
    let room_id = events[0]["roomId"].as_str().expect("room id").to_owned();

    let stored = store
        .live
        .identity_hash(&room_id, "live-anon")
        .await
        .expect("identity hash");
    assert!(stored.is_some_and(|h| h.starts_with("$argon2id$")));
}

#[tokio::test]
async fn live_join_password_accepts_and_rejects() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let config = WsConfig::test_config();
    let limits = RoomLimits::new();
    let room_id = room_with_password(&store, "live-pw-1").await;

    let accepted = handle_join_live(
        &store,
        &join_payload(Some(&room_id), "guest-ok", Some("live-pw-1")),
        None,
        &limits,
        &config,
        4000,
    )
    .await;
    assert_eq!(accepted[0]["type"], "room:snapshot", "{accepted:?}");

    let wrong = handle_join_live(
        &store,
        &join_payload(Some(&room_id), "guest-wrong", Some("not-the-password")),
        None,
        &limits,
        &config,
        4001,
    )
    .await;
    assert_eq!(rejected_reason(&wrong), Some("invalid_password"));

    let missing = handle_join_live(
        &store,
        &join_payload(Some(&room_id), "guest-none", None),
        None,
        &limits,
        &config,
        4002,
    )
    .await;
    assert_eq!(rejected_reason(&missing), Some("password_required"));

    // The rejected guest never entered the room.
    let state = store
        .live
        .get_state(&room_id)
        .await
        .expect("read")
        .expect("room");
    assert!(state.participants.contains_key("guest-ok"));
    assert!(!state.participants.contains_key("guest-wrong"));
    assert!(!state.participants.contains_key("guest-none"));
}

#[tokio::test]
async fn live_join_rate_limit_rejects_after_wrong_passwords() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let config = WsConfig::test_config();
    let limits = RoomLimits::new();
    let room_id = room_with_password(&store, "live-pw-2").await;

    // Burst of wrong-password attempts from one (room, user) bucket.
    for attempt in 0..ROOM_JOIN_CELLS {
        let events = handle_join_live(
            &store,
            &join_payload(Some(&room_id), "guest-brute", Some("wrong")),
            None,
            &limits,
            &config,
            5000 + i64::from(attempt),
        )
        .await;
        assert_eq!(rejected_reason(&events), Some("invalid_password"));
    }

    // The next attempt is refused as rate_limited even with the right
    // password: the bucket is checked before any password verify.
    let limited = handle_join_live(
        &store,
        &join_payload(Some(&room_id), "guest-brute", Some("live-pw-2")),
        None,
        &limits,
        &config,
        6000,
    )
    .await;
    assert_eq!(rejected_reason(&limited), Some("rate_limited"));

    // The bucket is per (room, user): another guest still joins.
    let other = handle_join_live(
        &store,
        &join_payload(Some(&room_id), "guest-other", Some("live-pw-2")),
        None,
        &limits,
        &config,
        6001,
    )
    .await;
    assert_eq!(other[0]["type"], "room:snapshot", "{other:?}");
}
