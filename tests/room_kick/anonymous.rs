//! Anonymous rooms: the owner acts with a verified `(userId, userSecret)`
//! pair instead of a session.

use axum::http::StatusCode;
use bakawatch_schema::instant::from_unix_millis;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_realtime::identity::hash_secret;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_store::test_helpers::live_store;

use super::common::*;

#[tokio::test]
async fn anonymous_owner_kicks_with_a_verified_pair() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let mut state = create_room_state("room-1", "anon-owner", OwnerKind::Anonymous, 1);
    state.add_participant(
        "anon-owner",
        Participant::new(Role::Owner, from_unix_millis(1)),
        1,
    );
    state.add_participant(
        "anon-mod",
        Participant::new(Role::Moderator, from_unix_millis(1)),
        1,
    );
    state.add_participant(
        "anon-guest",
        Participant::new(Role::Guest, from_unix_millis(1)),
        1,
    );
    put_room(&store, &state).await;
    store
        .live
        .set_identity_hash(
            "room-1",
            "anon-owner",
            &hash_secret("owner-secret").unwrap(),
        )
        .await
        .expect("identity hash");
    store
        .live
        .set_identity_hash("room-1", "anon-mod", &hash_secret("mod-secret").unwrap())
        .await
        .expect("identity hash");

    let (status, body) = kick(
        app(store.clone(), &sessions),
        "room-1",
        "anon-guest",
        json!({ "identity": { "userId": "anon-owner", "userSecret": "wrong" } }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    assert!(
        read_room(&store, "room-1")
            .await
            .participants
            .contains_key("anon-guest")
    );

    // A verified moderator pair is still refused: kick is the owner's alone.
    let (status, _) = kick(
        app(store.clone(), &sessions),
        "room-1",
        "anon-guest",
        json!({ "identity": { "userId": "anon-mod", "userSecret": "mod-secret" } }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = kick(
        app(store.clone(), &sessions),
        "room-1",
        "anon-guest",
        json!({ "identity": { "userId": "anon-owner", "userSecret": "owner-secret" } }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !read_room(&store, "room-1")
            .await
            .participants
            .contains_key("anon-guest")
    );
}
