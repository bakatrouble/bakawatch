//! `POST /api/rooms` over HTTP, and the rule that a join never creates: a
//! join naming a missing slug is refused as `room_not_found` and leaves no
//! live key, identity row, or SQL registry row behind.

use std::time::Duration;

use futures_util::SinkExt as _;
use serde_json::json;

use super::harness as h;

const TIMEOUT: Duration = Duration::from_secs(10);

#[tokio::test]
async fn account_custom_slug_creates_and_the_owner_joins() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();
    let slug = format!("rc-{tag}");
    let username = format!("e2erc{tag}");
    let (uid, cookie) = h::register(&e2e, &username).await;

    assert_eq!(h::create_room(&e2e, &cookie, Some(&slug)).await, slug);
    let stored = e2e
        .store
        .rooms
        .find_room(&slug)
        .await
        .expect("registry read")
        .expect("registry row");
    assert_eq!(stored.owner_ids(), [uid.as_str()]);
    assert!(stored.permanent, "custom slugs are permanent");

    let mut owner = h::ws_connect(&e2e, Some(&cookie)).await;
    owner.send(h::authed_join(Some(&slug))).await.expect("join");
    let snapshot = h::next_of_type(&mut owner, "room:snapshot", TIMEOUT)
        .await
        .expect("owner snapshot");
    assert_eq!(snapshot["roomId"], slug.as_str());
    assert_eq!(snapshot["payload"]["owners"][0], uid.as_str());
}

#[tokio::test]
async fn account_random_slug_creates_a_temporary_room() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();
    let username = format!("e2err{tag}");
    let (uid, cookie) = h::register(&e2e, &username).await;

    let room = h::create_room(&e2e, &cookie, None).await;
    assert!(
        bakawatch_store::repos::rooms::is_valid_slug(&room),
        "slug {room}"
    );
    let stored = e2e
        .store
        .rooms
        .find_room(&room)
        .await
        .expect("registry read")
        .expect("registry row");
    assert_eq!(stored.owner_ids(), [uid.as_str()]);
    assert!(!stored.permanent, "random slugs are temporary");
}

#[tokio::test]
async fn anonymous_random_slug_creates_and_custom_slug_is_refused() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();

    let room = h::create_room_anon(&e2e, &format!("anon-{tag}"), "anon-secret").await;
    assert!(
        bakawatch_store::repos::rooms::is_valid_slug(&room),
        "slug {room}"
    );

    let wanted = format!("nope-{tag}");
    let (status, body) = h::post_create_room(
        &e2e,
        None,
        &json!({ "roomId": wanted, "identity": { "userId": "anon-x", "userSecret": "s" } }),
    )
    .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["type"], "bakawatch:problem:custom_slug_requires_login");
    assert!(
        e2e.store
            .live
            .get_state(&wanted)
            .await
            .expect("live read")
            .is_none(),
        "a refused custom slug claims nothing"
    );
}

#[tokio::test]
async fn anonymous_creation_forbidden_when_disabled() {
    let e2e = h::spawn(false).await;
    let (status, body) = h::post_create_room(
        &e2e,
        None,
        &json!({ "identity": { "userId": "anon-f", "userSecret": "secret-f" } }),
    )
    .await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["type"], "bakawatch:problem:create_forbidden");
}

#[tokio::test]
async fn create_without_session_or_identity_is_unauthenticated() {
    let e2e = h::spawn(true).await;
    let (status, body) = h::post_create_room(&e2e, None, &json!({})).await;
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["type"], "bakawatch:problem:unauthenticated");
}

#[tokio::test]
async fn invalid_and_taken_custom_slugs_are_problems() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();
    let username = format!("e2etk{tag}");
    let (_uid, cookie) = h::register(&e2e, &username).await;

    let (status, body) =
        h::post_create_room(&e2e, Some(&cookie), &json!({ "roomId": "has space" })).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["type"], "bakawatch:problem:slug_invalid");

    let taken = format!("taken-{tag}");
    assert_eq!(h::create_room(&e2e, &cookie, Some(&taken)).await, taken);
    let (status, body) =
        h::post_create_room(&e2e, Some(&cookie), &json!({ "roomId": taken })).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["type"], "bakawatch:problem:slug_taken");
}

/// A join naming a slug nothing claimed is refused, and nothing is created:
/// no live key, no identity row, no SQL row. A later REST create of the same
/// slug still works (the slug was never claimed).
#[tokio::test]
async fn join_of_a_missing_slug_is_refused_and_creates_nothing() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();
    let ghost = format!("ghost-{tag}");

    let mut guest = h::ws_connect(&e2e, None).await;
    guest
        .send(h::anon_join(Some(&ghost), "ghost-user", "ghost-secret"))
        .await
        .expect("join");
    let rejected = h::next_of_type(&mut guest, "room:join:rejected", TIMEOUT)
        .await
        .expect("missing room must be refused");
    assert_eq!(rejected["payload"]["reason"], "room_not_found");
    assert_eq!(rejected["payload"]["roomId"], ghost.as_str());

    assert!(
        e2e.store
            .live
            .get_state(&ghost)
            .await
            .expect("live read")
            .is_none()
    );
    assert!(
        e2e.store
            .live
            .identity_hash(&ghost, "ghost-user")
            .await
            .expect("identity read")
            .is_none()
    );
    assert!(
        e2e.store
            .rooms
            .find_room(&ghost)
            .await
            .expect("registry read")
            .is_none()
    );

    let username = format!("e2egh{tag}");
    let (_uid, cookie) = h::register(&e2e, &username).await;
    assert_eq!(h::create_room(&e2e, &cookie, Some(&ghost)).await, ghost);
}
