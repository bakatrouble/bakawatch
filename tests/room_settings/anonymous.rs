//! Anonymous owner/moderator pairs: verified pairs keep their fields but
//! never the slug; wrong secrets get 403 and persist nothing.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use crate::support::kevy_store::KevyStore;

use bakasync_store::valkey::keys;
use bakasync_ws::realtime::identity::hash_secret;
use bakasync_ws::realtime::state::{
    OwnerKind, Participant, Role, add_participant, create_room_state,
};

use super::helpers::*;

#[tokio::test]
async fn anonymous_owner_keeps_password_and_display_name_but_not_slug() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    let pair = json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"} });

    let mut body = json!({ "joinPassword": "anon-pw", "displayName": "Anon Lounge" });
    for (key, value) in pair.as_object().expect("object").iter() {
        body[key] = value.clone();
    }
    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        body,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["displayName"], "Anon Lounge");
    let stored = read_room(&rooms, "room-1");
    assert!(stored.room_security.join_password_enabled);
    assert_eq!(stored.display_name.as_deref(), Some("Anon Lounge"));

    // The slug stays signed-in-owner-only for anonymous owners.
    let mut body = json!({ "slug": "anon-slug" });
    for (key, value) in pair.as_object().expect("object").iter() {
        body[key] = value.clone();
    }
    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        body,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"], "unauthorized");
    assert!(rooms.has_key(&keys::room_state("room-1")));
    assert!(!rooms.has_key(&keys::room_state("anon-slug")));
}

/// SYNC-190: the anonymous owner's public id with the wrong secret must not
/// inherit the owner role. Every owner-only field 403s and nothing persists.
#[tokio::test]
async fn anonymous_owner_wrong_secret_gets_403_and_persists_nothing() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    let before = read_room(&rooms, "room-1");

    for body in [
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "joinPassword": "nope" }),
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "defaultRole": "moderator" }),
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "youtubeIframe": true }),
    ] {
        let (status, response) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            body.clone(),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "wrong secret refused {body}");
        assert_eq!(response["error"], "unauthorized");
    }
    assert_eq!(read_room(&rooms, "room-1"), before, "nothing persists");
}

/// SYNC-190: the anonymous moderator's public id with the wrong secret must
/// not keep the moderator role for the display name.
#[tokio::test]
async fn anonymous_moderator_wrong_secret_gets_403_on_display_name() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "mod-1", Participant::new(Role::Moderator, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    rooms.hset(
        &keys::room_identity("room-1"),
        "mod-1",
        &hash_secret("mod-secret").unwrap(),
    );

    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "mod-1", "userSecret": "wrong"}, "displayName": "Hijack" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"], "unauthorized");
    assert_eq!(read_room(&rooms, "room-1").display_name, None);
}

/// SYNC-190: the verified pairs still succeed on the fields each role may
/// change (and the moderator role is still enforced for owner-only fields).
#[tokio::test]
async fn anonymous_correct_pairs_still_succeed() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "mod-1", Participant::new(Role::Moderator, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    rooms.hset(
        &keys::room_identity("room-1"),
        "mod-1",
        &hash_secret("mod-secret").unwrap(),
    );

    let (status, _) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"}, "joinPassword": "anon-pw" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        read_room(&rooms, "room-1")
            .room_security
            .join_password_enabled
    );

    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "mod-1", "userSecret": "mod-secret"}, "displayName": "Mod Lounge" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["displayName"], "Mod Lounge");

    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "mod-1", "userSecret": "mod-secret"}, "joinPassword": "nope" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"], "unauthorized");
}
