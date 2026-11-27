//! Owner password, empty, and invalid payloads: setting and clearing the
//! join password (bumping the admission version), empty bodies, and
//! all-or-nothing rejection of bad fields.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use super::helpers::*;
use bakawatch_store::test_helpers::live_store;

#[tokio::test]
async fn owner_sets_password_and_response_carries_new_version() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, uid) = register(&sessions, &store, "Owner").await;

    put_room(&store, &owner_room(&uid)).await;
    let before = read_room(&store, "room-1")
        .await
        .room_security
        .admission_version;

    let (status, body) = patch(
        app(store.clone(), &sessions),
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
        read_room(&store, "room-1")
            .await
            .room_security
            .join_password_enabled
    );
}

#[tokio::test]
async fn owner_clears_password_with_null() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, uid) = register(&sessions, &store, "Owner").await;

    let mut state = owner_room(&uid);
    state.room_security.join_password_enabled = true;
    put_room(&store, &state).await;

    let (status, _) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "joinPassword": null }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !read_room(&store, "room-1")
            .await
            .room_security
            .join_password_enabled
    );
}

#[tokio::test]
async fn empty_body_changes_nothing_but_still_checks_auth() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, uid) = register(&sessions, &store, "Owner").await;

    put_room(&store, &owner_room(&uid)).await;

    let (status, body) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({}),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");

    // No identity at all is forbidden, even for `{}`.
    let (status, body) = patch(app(store.clone(), &sessions), "room-1", json!({}), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn bad_fields_reject_all_or_nothing() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, uid) = register(&sessions, &store, "Owner").await;

    put_room(&store, &owner_room(&uid)).await;

    // A good password plus a bad slug: `slug_invalid`, and the password
    // must not land either.
    let (status, body) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "joinPassword": "s3cret", "slug": "has spaces" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "slug_invalid");
    assert_eq!(body["type"], "bakawatch:problem:slug_invalid");
    let stored = read_room(&store, "room-1").await;
    assert!(!stored.room_security.join_password_enabled);
    assert_eq!(stored.owner_ids(), [uid.as_str()]);

    // Range and rule failures are the settings validation's `invalid_payload`.
    // A value of the wrong JSON type (a boolean given as text) fails the
    // `Json` shape and answers axum's 422, normalized to `unprocessable_entity`.
    for (body, status, error) in [
        (
            json!({ "joinPassword": "" }),
            StatusCode::BAD_REQUEST,
            "invalid_payload",
        ),
        (
            json!({ "defaultRole": "owner" }),
            StatusCode::BAD_REQUEST,
            "invalid_payload",
        ),
        (
            json!({ "defaultRole": null }),
            StatusCode::BAD_REQUEST,
            "invalid_payload",
        ),
        (
            json!({ "displayName": "n".repeat(65) }),
            StatusCode::BAD_REQUEST,
            "invalid_payload",
        ),
        (
            json!({ "slug": "  " }),
            StatusCode::BAD_REQUEST,
            "invalid_payload",
        ),
        (
            json!({ "youtubeIframe": "yes" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "unprocessable_entity",
        ),
    ] {
        let (got, response) = patch(
            bakawatch_api::routes::transport::problem::with_problem_layer(app(
                store.clone(),
                &sessions,
            )),
            "room-1",
            body.clone(),
            Some(&cookie),
        )
        .await;
        assert_eq!(got, status, "rejects {body}");
        assert_eq!(response["error"], error);
    }
}

/// `defaultRole` is not tri-state: explicit null is `invalid_payload` and
/// persists nothing.
#[tokio::test]
async fn default_role_null_is_invalid_payload() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, uid) = register(&sessions, &store, "Owner").await;

    put_room(&store, &owner_room(&uid)).await;
    let before = read_room(&store, "room-1")
        .await
        .room_security
        .default_join_role;

    let (status, response) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "defaultRole": null }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"], "invalid_payload");
    assert_eq!(
        read_room(&store, "room-1")
            .await
            .room_security
            .default_join_role,
        before,
        "nothing persists"
    );
}
