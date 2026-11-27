//! Anonymous rooms: the moderator acts with a verified `(userId, userSecret)`
//! pair instead of a session.

use axum::http::StatusCode;
use bakawatch_schema::instant::from_unix_millis;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_realtime::identity::hash_secret;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::state::add_participant;
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_store::test_helpers::live_store;

use super::common::*;

#[tokio::test]
async fn anonymous_moderator_kicks_with_a_verified_pair() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let mut state = create_room_state("room-1", "anon-owner", OwnerKind::Anonymous, 1);
    add_participant(
        &mut state,
        "anon-owner",
        Participant::new(Role::Owner, from_unix_millis(1)),
        1,
    );
    add_participant(
        &mut state,
        "anon-mod",
        Participant::new(Role::Moderator, from_unix_millis(1)),
        1,
    );
    add_participant(
        &mut state,
        "anon-guest",
        Participant::new(Role::Guest, from_unix_millis(1)),
        1,
    );
    put_room(&store, &state).await;
    store
        .live
        .set_identity_hash("room-1", "anon-mod", &hash_secret("mod-secret").unwrap())
        .await
        .expect("identity hash");

    let (status, body) = kick(
        app(store.clone(), &sessions),
        "room-1",
        "anon-guest",
        json!({ "identity": { "userId": "anon-mod", "userSecret": "wrong" } }),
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

    let (status, _) = kick(
        app(store.clone(), &sessions),
        "room-1",
        "anon-guest",
        json!({ "identity": { "userId": "anon-mod", "userSecret": "mod-secret" } }),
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
