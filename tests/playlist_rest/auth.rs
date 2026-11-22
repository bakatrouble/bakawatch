//! Who may mutate the playlist: signed-in owners, anonymous moderators
//! and guests, outsiders, and signed-in non-participants.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakasync_domain::state::{Participant, Role};
use bakasync_ws::WsState;

use super::helpers::*;
use bakasync_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn signed_in_owner_rename_ok_and_fans_out() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &room_with_items("room-1", &owner, vec![item("item-0", "old")]),
    )
    .await;
    let ws = WsState::new();
    let mut rx = ws.subscribe();

    let (status, body) = call(
        app(rooms.clone(), accounts, &sessions, ws),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        Some(&cookie),
        json!({"name": "new"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"]["playlist"][0]["name"], "new");
    assert_eq!(
        body["state"]["structuralRevision"], 2,
        "one bump from the created 1"
    );
    let snapshot = snapshot_of(&mut rx);
    assert_eq!(snapshot["payload"]["state"]["playlist"][0]["name"], "new");
}

#[tokio::test]
async fn anonymous_moderator_remove_ok_guest_forbidden() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;

    let rooms = valkey.store.clone();
    let mut state = room_with_items(
        "room-1",
        "owner-1",
        vec![item("item-0", "a"), item("item-1", "b")],
    );
    state
        .participants
        .insert("mod-1".to_owned(), Participant::new(Role::Moderator, 1));
    state
        .participants
        .insert("guest-1".to_owned(), Participant::new(Role::Guest, 1));
    put_room(&valkey.kv, &state).await;
    for (user, secret) in [("mod-1", "s-mod"), ("guest-1", "s-guest")] {
        store_identity(&valkey.kv, "room-1", user, secret).await;
    }

    // Moderator removes through the anonymous pair.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "DELETE",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"identity": {"userId": "mod-1", "userSecret": "s-mod"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"]["playlist"].as_array().unwrap().len(), 1);

    // Guest with a verified identity is still denied: same rule the WS gate
    // applies, decided through the shared gate function.
    let (status, body) = call(
        app(rooms.clone(), accounts, &sessions, WsState::new()),
        "DELETE",
        "/api/rooms/room-1/playlist/items/item-1",
        None,
        json!({"identity": {"userId": "guest-1", "userSecret": "s-guest"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");
    assert_eq!(body["type"], "bakasync:problem:unauthorized");
}

#[tokio::test]
async fn outsiders_unknown_rooms_and_bad_pairs_are_rejected() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;

    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &room_with_items("room-1", "owner-1", vec![item("item-0", "a")]),
    )
    .await;
    store_identity(&valkey.kv, "room-1", "mod-1", "s-mod").await;

    // Verified identity but no participant row: the default join role
    // (guest) denies, like a joined guest socket.
    store_identity(&valkey.kv, "room-1", "stranger", "s-stranger").await;
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x", "identity": {"userId": "stranger", "userSecret": "s-stranger"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");

    // Wrong secret fails closed.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x", "identity": {"userId": "mod-1", "userSecret": "wrong"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // No identity at all fails closed.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Unknown room is 404 even for a would-be owner.
    let (status, body) = call(
        app(rooms.clone(), accounts, &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/nope/playlist/items/item-0",
        None,
        json!({"name": "x", "identity": {"userId": "mod-1", "userSecret": "s-mod"}}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "room_not_found");
}

#[tokio::test]
async fn signed_in_moderator_participant_allowed_stranger_denied() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (owner, _) = register(&sessions, &accounts, "Owner").await;
    let (moderator, mod_cookie) = register(&sessions, &accounts, "Mod").await;
    let (_, stranger_cookie) = register(&sessions, &accounts, "Stranger").await;

    let rooms = valkey.store.clone();
    let mut state = room_with_items("room-1", &owner, vec![item("item-0", "a")]);
    state
        .participants
        .insert(moderator.clone(), Participant::new(Role::Moderator, 1));
    put_room(&valkey.kv, &state).await;
    let build = || app(rooms.clone(), accounts.clone(), &sessions, WsState::new());

    let (status, _) = call(
        build(),
        "DELETE",
        "/api/rooms/room-1/playlist/items/item-0",
        Some(&mod_cookie),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The stranger has no participant row: default guest denies.
    let (status, body) = call(
        build(),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        Some(&stranger_cookie),
        json!({"name": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");
}
