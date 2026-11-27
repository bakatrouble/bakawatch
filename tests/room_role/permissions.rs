//! Session and anonymous permission paths: non-owner sessions, no identity
//! at all, and the anonymous browser-kept pair.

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
async fn non_owner_sessions_cannot_change_roles() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (owner_cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (mod_cookie, mod_uid) = register(&sessions, &store, "Mod").await;
    let (guest_cookie, guest_uid) = register(&sessions, &store, "Guest").await;

    let mut state = owner_room_with_guest(&owner_uid, &guest_uid);
    add_participant(
        &mut state,
        &mod_uid,
        Participant::new(Role::Moderator, from_unix_millis(1)),
        1,
    );
    put_room(&store, &state).await;

    // Moderators and guests both read `unauthorized`.
    for cookie in [&mod_cookie, &guest_cookie] {
        let (status, body) = put_role(
            app(store.clone(), &sessions),
            "room-1",
            &guest_uid,
            json!({ "role": "moderator" }),
            Some(cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "unauthorized");
    }
    // No identity at all is `forbidden`, like the delete path.
    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
    assert_eq!(
        read_room(&store, "room-1").await.participants[&guest_uid].role,
        Role::Guest
    );
    let _ = owner_cookie;
}

#[tokio::test]
async fn anonymous_owner_uses_the_browser_kept_pair() {
    let sessions = MemoryStore::default();
    let store = live_store().await;

    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(
        &mut state,
        "anon-1",
        Participant::new(Role::Owner, from_unix_millis(1)),
        1,
    );
    add_participant(
        &mut state,
        "anon-2",
        Participant::new(Role::Guest, from_unix_millis(1)),
        1,
    );
    put_room(&store, &state).await;
    store
        .live
        .set_identity_hash("room-1", "anon-1", &hash_secret("anon-secret").unwrap())
        .await
        .expect("identity hash");
    store
        .live
        .set_identity_hash("room-1", "anon-2", &hash_secret("guest-secret").unwrap())
        .await
        .expect("identity hash");

    let pair = json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"}, "role": "moderator" });
    let (status, _) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "anon-2",
        pair,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        read_room(&store, "room-1").await.participants["anon-2"].role,
        Role::Moderator
    );

    // A wrong secret never reaches the role decision.
    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "anon-2",
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "role": "guest" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    assert_eq!(
        read_room(&store, "room-1").await.participants["anon-2"].role,
        Role::Moderator
    );

    // A verified non-owner still reads `unauthorized`.
    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "anon-2",
        json!({ "identity": {"userId": "anon-2", "userSecret": "guest-secret"}, "role": "moderator" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
}
