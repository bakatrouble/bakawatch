use serde_json::{Value, json};

use bakawatch_ratelimit::room::{ROOM_JOIN_CELLS, RoomLimits};
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::dispatch::store_join::*;
use bakawatch_realtime::identity::argon::set_join_password;
use bakawatch_realtime::room::lifecycle::admission::create_room;
use bakawatch_realtime::room::store::room_state_update;
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::ws::ServerMessage;
use governor::clock::FakeRelativeClock;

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

/// Create a room as the anonymous `live-owner` (random slug) through the
/// REST creation path, then set its join password. Returns the room id.
async fn room_with_password(store: &bakawatch_store::Store, password: &str) -> String {
    let config = WsConfig::test_config();
    let owner = Caller::Anonymous {
        user_id: "live-owner".to_owned(),
        user_secret: "live-owner-secret".to_owned(),
    };
    let room_id = create_room(store, &owner, None, &config)
        .await
        .expect("create room");
    room_state_update(store, &room_id, |state| {
        set_join_password(state, password, 3000)
    })
    .await
    .expect("set join password");
    room_id
}

fn rejected_reason(events: &[ServerMessage]) -> Option<&str> {
    assert_eq!(events.len(), 1, "one reply: {events:?}");
    match &events[0] {
        ServerMessage::RoomJoinRejected(rejected) => Some(rejected.payload.reason.as_str()),
        _ => None,
    }
}

/// A join naming a missing slug is refused with `room_not_found` and creates
/// nothing: no live key, no identity row, no SQL registry row. The same holds
/// for a join with no room id at all.
#[tokio::test]
async fn live_join_on_missing_slug_is_refused_and_creates_nothing() {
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

    let events = handle_join_live(&store, &payload, None, &limits, &config, 1000).await;
    assert_eq!(rejected_reason(&events), Some("room_not_found"));
    let ServerMessage::RoomJoinRejected(rejected) = &events[0] else {
        panic!("expected room:join:rejected");
    };
    assert_eq!(rejected.payload.room_id.as_deref(), Some(slug));

    assert!(
        store
            .live
            .get_state(slug)
            .await
            .expect("live read")
            .is_none()
    );
    assert!(
        store
            .live
            .identity_hash(slug, "live-anon")
            .await
            .expect("identity read")
            .is_none()
    );
    assert!(
        store
            .rooms
            .find_room(slug)
            .await
            .expect("sql read")
            .is_none()
    );

    // A repeat join (the reconnect case) is refused the same way.
    let again = handle_join_live(&store, &payload, None, &limits, &config, 1001).await;
    assert_eq!(rejected_reason(&again), Some("room_not_found"));
    assert!(
        store
            .live
            .get_state(slug)
            .await
            .expect("live read")
            .is_none()
    );

    // No room named: refused with no room id, nothing created.
    let blank = json!({
        "roomId": "   ",
        "userId": "live-anon",
        "userSecret": "live-secret",
        "sessionKind": "room",
    });
    let events = handle_join_live(&store, &blank, None, &limits, &config, 1002).await;
    assert_eq!(rejected_reason(&events), Some("room_not_found"));
    let ServerMessage::RoomJoinRejected(rejected) = &events[0] else {
        panic!("expected room:join:rejected");
    };
    assert!(rejected.payload.room_id.is_none());
}

/// An account join on a missing slug is refused the same way, and the
/// account's identity-free join never creates the room.
#[tokio::test]
async fn live_account_join_on_missing_slug_is_refused() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let config = WsConfig::test_config();
    let limits = RoomLimits::new();
    let account = Caller::Account {
        user_id: "live-account".to_owned(),
        site_role: SiteRole::User,
    };
    let payload = json!({ "roomId": "t09-account-ghost", "sessionKind": "room" });
    let events = handle_join_live(&store, &payload, Some(account), &limits, &config, 1000).await;
    assert_eq!(rejected_reason(&events), Some("room_not_found"));
    assert!(
        store
            .live
            .get_state("t09-account-ghost")
            .await
            .expect("live read")
            .is_none()
    );
}

/// A room created over REST joins: the owner's stored identity verifies on
/// the first join, and the room holds the owner as its owner.
#[tokio::test]
async fn live_join_of_created_room_succeeds() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let config = WsConfig::test_config();
    let limits = RoomLimits::new();
    let owner = Caller::Anonymous {
        user_id: "live-owner".to_owned(),
        user_secret: "live-owner-secret".to_owned(),
    };
    let room_id = create_room(&store, &owner, None, &config)
        .await
        .expect("create room");

    let owner_join = json!({
        "roomId": room_id,
        "userId": "live-owner",
        "userSecret": "live-owner-secret",
        "sessionKind": "room",
    });
    let events = handle_join_live(&store, &owner_join, None, &limits, &config, 2000).await;
    assert_eq!(events[0].message_type(), "room:snapshot", "{events:?}");

    // The stored identity refuses a different secret for the same user id.
    let impostor = json!({
        "roomId": room_id,
        "userId": "live-owner",
        "userSecret": "not-the-owner",
        "sessionKind": "room",
    });
    let events = handle_join_live(&store, &impostor, None, &limits, &config, 2001).await;
    assert_eq!(rejected_reason(&events), Some("identity_mismatch"));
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
    assert_eq!(accepted[0].message_type(), "room:snapshot", "{accepted:?}");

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
    // A fake clock: the join bucket refills one cell per 6 s of wall-clock
    // time, so a real clock would let a slow run refill it mid-test. Only
    // an explicit `advance` moves this one.
    let limits = RoomLimits::with_clock(&FakeRelativeClock::default());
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
    assert_eq!(other[0].message_type(), "room:snapshot", "{other:?}");
}
