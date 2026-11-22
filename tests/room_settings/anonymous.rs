//! Anonymous owner/moderator pairs: verified pairs keep their fields but
//! never the slug; wrong secrets get 403 and persist nothing.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakasync_domain::state::{OwnerKind, Participant, Role, add_participant, create_room_state};
use bakasync_realtime::identity::hash_secret;
use bakasync_store::valkey::keys;

use super::helpers::*;
use bakasync_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn anonymous_owner_keeps_password_and_display_name_but_not_slug() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;

    let rooms = valkey.store.clone();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    put_room(&valkey.kv, &state).await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "anon-1",
            &hash_secret("anon-secret").unwrap(),
        )
        .await;
    let pair = json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"} });

    let mut body = json!({ "joinPassword": "anon-pw", "displayName": "Anon Lounge" });
    for (key, value) in pair.as_object().expect("object") {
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
    let stored = read_room(&valkey.kv, "room-1").await;
    assert!(stored.room_security.join_password_enabled);
    assert_eq!(stored.display_name.as_deref(), Some("Anon Lounge"));

    // The slug stays signed-in-owner-only for anonymous owners.
    let mut body = json!({ "slug": "anon-slug" });
    for (key, value) in pair.as_object().expect("object") {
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
    assert!(valkey.kv.has_key(&keys::room_state("room-1")).await);
    assert!(!valkey.kv.has_key(&keys::room_state("anon-slug")).await);
}

/// The anonymous owner's public id with the wrong secret must not
/// inherit the owner role. Every owner-only field 403s and nothing persists.
#[tokio::test]
async fn anonymous_owner_wrong_secret_gets_403_and_persists_nothing() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;

    let rooms = valkey.store.clone();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    put_room(&valkey.kv, &state).await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "anon-1",
            &hash_secret("anon-secret").unwrap(),
        )
        .await;
    let before = read_room(&valkey.kv, "room-1").await;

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
    assert_eq!(
        read_room(&valkey.kv, "room-1").await,
        before,
        "nothing persists"
    );
}

/// The anonymous moderator's public id with the wrong secret must
/// not keep the moderator role for the display name.
#[tokio::test]
async fn anonymous_moderator_wrong_secret_gets_403_on_display_name() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;

    let rooms = valkey.store.clone();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "mod-1", Participant::new(Role::Moderator, 1), 1);
    put_room(&valkey.kv, &state).await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "anon-1",
            &hash_secret("anon-secret").unwrap(),
        )
        .await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "mod-1",
            &hash_secret("mod-secret").unwrap(),
        )
        .await;

    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "mod-1", "userSecret": "wrong"}, "displayName": "Hijack" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"], "unauthorized");
    assert_eq!(read_room(&valkey.kv, "room-1").await.display_name, None);
}

/// The verified pairs still succeed on the fields each role may
/// change (and the moderator role is still enforced for owner-only fields).
#[tokio::test]
async fn anonymous_correct_pairs_still_succeed() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;

    let rooms = valkey.store.clone();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "mod-1", Participant::new(Role::Moderator, 1), 1);
    put_room(&valkey.kv, &state).await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "anon-1",
            &hash_secret("anon-secret").unwrap(),
        )
        .await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "mod-1",
            &hash_secret("mod-secret").unwrap(),
        )
        .await;

    let (status, _) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"}, "joinPassword": "anon-pw" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        read_room(&valkey.kv, "room-1")
            .await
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
