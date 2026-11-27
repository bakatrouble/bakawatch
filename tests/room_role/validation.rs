//! Payload, target and room validation: bad roles, unknown participants,
//! and a missing room.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_schema::room::Role;
use bakawatch_store::test_helpers::live_store;

use super::common::*;

#[tokio::test]
async fn unknown_target_nacks_target_not_in_room() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "nobody",
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "target_not_in_room");
}

#[tokio::test]
async fn bad_roles_nack_invalid_payload() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    // `owner` is an ordinary role for the edit: it promotes the guest.
    let (status, _) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        &guest_uid,
        json!({ "role": "owner" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Unknown strings, missing roles, and non-object bodies fail the shape:
    // axum's `Json` rejection answers them (422). A role given as a number is
    // a syntax-class rejection in serde_json's enum decoder: 400 bad_request.
    for (body, status, code) in [
        (
            json!({ "role": "superadmin" }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "unprocessable_entity",
        ),
        (
            json!({}),
            StatusCode::UNPROCESSABLE_ENTITY,
            "unprocessable_entity",
        ),
        (
            json!("moderator"),
            StatusCode::UNPROCESSABLE_ENTITY,
            "unprocessable_entity",
        ),
        (
            json!({ "role": 42 }),
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
    ] {
        let (got, response) = put_role(
            bakawatch_api::routes::transport::problem::with_problem_layer(app(
                store.clone(),
                &sessions,
            )),
            "room-1",
            &guest_uid,
            body.clone(),
            Some(&cookie),
        )
        .await;
        assert_eq!(got, status, "rejected {body} => {response}");
        assert_eq!(response["error"], code);
    }
    // The promotion above stands: the bad roles changed nothing after it.
    assert_eq!(
        read_room(&store, "room-1").await.participants[&guest_uid].role,
        Role::Owner
    );
}

#[tokio::test]
async fn unknown_room_nacks_room_not_found() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, _) = register(&sessions, &store, "Owner").await;

    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "missing-room",
        "anyone",
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "room_not_found");
}
