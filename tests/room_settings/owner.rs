//! Owner password, empty, and invalid payloads: setting and clearing the
//! join password (bumping the admission version), empty bodies, and
//! all-or-nothing rejection of bad fields.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use super::helpers::*;
use bakasync_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn owner_sets_password_and_response_carries_new_version() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room(&uid)).await;
    let before = read_room(&valkey.kv, "room-1")
        .await
        .room_security
        .admission_version;

    let (status, body) = patch(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        json!({ "joinPassword": "s3cret-pw" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");
    assert_eq!(body["roomSecurity"]["joinPasswordEnabled"], true);
    assert_eq!(body["roomSecurity"]["admissionVersion"], before + 1);
    assert!(
        read_room(&valkey.kv, "room-1")
            .await
            .room_security
            .join_password_enabled
    );
}

#[tokio::test]
async fn owner_clears_password_with_null() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    let mut state = owner_room(&uid);
    state.room_security.join_password_enabled = true;
    put_room(&valkey.kv, &state).await;

    let (status, _) = patch(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        json!({ "joinPassword": null }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !read_room(&valkey.kv, "room-1")
            .await
            .room_security
            .join_password_enabled
    );
}

#[tokio::test]
async fn empty_body_changes_nothing_but_still_checks_auth() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room(&uid)).await;

    let (status, body) = patch(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        json!({}),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");

    // No identity at all is forbidden, even for `{}`.
    let (status, body) = patch(
        app(rooms.clone(), live_sql(&valkey.store).await, &sessions),
        "room-1",
        json!({}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn bad_fields_reject_all_or_nothing() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room(&uid)).await;

    // A good password plus a bad slug: `slug_invalid`, and the password
    // must not land either.
    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "joinPassword": "s3cret", "slug": "has spaces" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "slug_invalid");
    assert_eq!(body["type"], "bakasync:problem:slug_invalid");
    let stored = read_room(&valkey.kv, "room-1").await;
    assert!(!stored.room_security.join_password_enabled);
    assert_eq!(stored.owner_id, uid);

    for (body, error) in [
        (json!({ "joinPassword": "" }), "invalid_payload"),
        (json!({ "defaultRole": "owner" }), "invalid_payload"),
        (json!({ "defaultRole": null }), "invalid_payload"),
        (json!({ "youtubeIframe": "yes" }), "invalid_payload"),
        (json!({ "displayName": "n".repeat(65) }), "invalid_payload"),
        (json!({ "slug": "  " }), "invalid_payload"),
    ] {
        let (status, response) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            body.clone(),
            Some(&cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "rejects {body}");
        assert_eq!(response["error"], error);
    }
}

/// `defaultRole` is not tri-state — explicit null is
/// `invalid_payload` and persists nothing.
#[tokio::test]
async fn default_role_null_is_invalid_payload() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room(&uid)).await;
    let before = read_room(&valkey.kv, "room-1")
        .await
        .room_security
        .default_join_role;

    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "defaultRole": null }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"], "invalid_payload");
    assert_eq!(
        read_room(&valkey.kv, "room-1")
            .await
            .room_security
            .default_join_role,
        before,
        "nothing persists"
    );
}
