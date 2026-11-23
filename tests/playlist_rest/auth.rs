//! Who may mutate the playlist: signed-in owners, anonymous moderators
//! and guests, outsiders, and signed-in non-participants.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::room::{Participant, Role};
use bakawatch_store::Store;
use bakawatch_store::test_helpers::live_store;
use bakawatch_ws::WsState;

use super::helpers::*;

fn plain_ws(store: &Store) -> WsState {
    WsState::new(RoomHub::new(store.clone()))
}

#[tokio::test]
async fn signed_in_owner_rename_ok_and_fans_out() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (owner, cookie) = register(&sessions, &store, "Owner").await;

    put_room(
        &store,
        &room_with_items("room-1", &owner, vec![item("item-0", "old")]),
    )
    .await;
    let ws = plain_ws(&store);
    let mut rx = ws.subscribe();

    let (status, body) = call(
        app(store.clone(), &sessions, ws),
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
    let store = live_store().await;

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
    put_room(&store, &state).await;
    for (user, secret) in [("mod-1", "s-mod"), ("guest-1", "s-guest")] {
        store_identity(&store, "room-1", user, secret).await;
    }

    // Moderator removes through the anonymous pair.
    let (status, body) = call(
        app(store.clone(), &sessions, plain_ws(&store)),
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
        app(store.clone(), &sessions, plain_ws(&store)),
        "DELETE",
        "/api/rooms/room-1/playlist/items/item-1",
        None,
        json!({"identity": {"userId": "guest-1", "userSecret": "s-guest"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");
    assert_eq!(body["type"], "bakawatch:problem:unauthorized");
}

#[tokio::test]
async fn outsiders_unknown_rooms_and_bad_pairs_are_rejected() {
    let sessions = MemoryStore::default();
    let store = live_store().await;

    put_room(
        &store,
        &room_with_items("room-1", "owner-1", vec![item("item-0", "a")]),
    )
    .await;
    store_identity(&store, "room-1", "mod-1", "s-mod").await;

    // Verified identity but no participant row: the default join role
    // (guest) denies, like a joined guest socket.
    store_identity(&store, "room-1", "stranger", "s-stranger").await;
    let (status, body) = call(
        app(store.clone(), &sessions, plain_ws(&store)),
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
        app(store.clone(), &sessions, plain_ws(&store)),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x", "identity": {"userId": "mod-1", "userSecret": "wrong"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // No identity at all fails closed.
    let (status, body) = call(
        app(store.clone(), &sessions, plain_ws(&store)),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Unknown room is 404 even for a would-be owner.
    let (status, body) = call(
        app(store.clone(), &sessions, plain_ws(&store)),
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
    let store = live_store().await;
    let (owner, _) = register(&sessions, &store, "Owner").await;
    let (moderator, mod_cookie) = register(&sessions, &store, "Mod").await;
    let (_, stranger_cookie) = register(&sessions, &store, "Stranger").await;

    let mut state = room_with_items("room-1", &owner, vec![item("item-0", "a")]);
    state
        .participants
        .insert(moderator.clone(), Participant::new(Role::Moderator, 1));
    put_room(&store, &state).await;
    let build = || app(store.clone(), &sessions, plain_ws(&store));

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
