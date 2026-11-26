//! `ALLOW_ANONYMOUS=true`: anonymous random creation works, anonymous
//! custom slugs are rejected, a logged-in user claims a custom slug, and a
//! second claim loses.
//!
//! Needs live Valkey: `VALKEY_TEST_URL=redis://127.0.0.1:<port>
//! cargo test --test e2e -- --ignored`
//! (start Valkey with
//! `docker run -d --rm -p 127.0.0.1:<port>:6379 valkey/valkey:9.1-alpine`).
//!
//! Deviation: the second claim over WS *joins* the existing room (the claim
//! race only surfaces `slug_taken` when the winner's record is gone, which
//! cannot be sequenced deterministically). `slug_taken` is asserted through
//! the atomic store claim instead; the WS second-claim joins as guest.

use std::time::Duration;

use futures_util::SinkExt as _;

use super::harness as h;

const TIMEOUT: Duration = Duration::from_secs(10);

#[tokio::test]
async fn slug_rules_random_custom_and_second_claim() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();

    // 1. Anonymous creation with a random slug works, and the owner joins it.
    let random_room = h::create_room_anon(&e2e, "anon-r", "secret-r").await;
    assert!(
        bakawatch_store::slugs::is_valid_slug(&random_room),
        "random slug {random_room} must match the charset"
    );
    let mut anon = h::ws_connect(&e2e, None).await;
    anon.send(h::anon_join(Some(&random_room), "anon-r", "secret-r"))
        .await
        .unwrap();
    h::next_of_type(&mut anon, "room:snapshot", TIMEOUT)
        .await
        .expect("anonymous owner joins the random room");

    // 2. An anonymous custom slug is refused over REST (login required).
    let wanted = format!("wanted-{tag}");
    let (status, body) = h::post_create_room(
        &e2e,
        None,
        &serde_json::json!({ "roomId": wanted, "identity": { "userId": "anon-c", "userSecret": "secret-c" } }),
    )
    .await;
    assert_eq!(status, 403, "anonymous custom slug: {body}");
    assert_eq!(body["type"], "bakawatch:problem:custom_slug_requires_login");

    // 3. A logged-in user claims the custom slug and owns the room.
    let slug = format!("claim-{tag}");
    let username_a = format!("e2eclaima{tag}");
    let (uid_a, cookie_a) = h::register(&e2e, &username_a).await;
    assert_eq!(h::create_room(&e2e, &cookie_a, Some(&slug)).await, slug);
    let mut owner = h::ws_connect(&e2e, Some(&cookie_a)).await;
    owner.send(h::authed_join(Some(&slug))).await.unwrap();
    let snapshot = h::next_of_type(&mut owner, "room:snapshot", TIMEOUT)
        .await
        .expect("custom claim snapshot");
    assert_eq!(snapshot["roomId"], slug.as_str());
    assert_eq!(snapshot["payload"]["ownerId"], uid_a.as_str());

    // 4. The atomic claim for the same slug loses: `slug_taken`.
    let loser_json = serde_json::to_string(&bakawatch_schema::room::create_room_state(
        &slug,
        "someone-else",
        bakawatch_schema::room::OwnerKind::User,
        1,
    ))
    .expect("loser state serializes");
    let err = bakawatch_realtime::room::lifecycle::slugs::claim_custom_slug(
        &e2e.store,
        &slug,
        &loser_json,
    )
    .await
    .expect_err("second claim must lose");
    assert_eq!(err.reason(), "slug_taken");

    // 5. A second REST claim is refused as slug_taken; a join of the taken
    // slug still joins the existing room as guest.
    let username_b = format!("e2eclaimb{tag}");
    let (uid_b, cookie_b) = h::register(&e2e, &username_b).await;
    assert_ne!(uid_a, uid_b);
    let (status, body) = h::post_create_room(
        &e2e,
        Some(&cookie_b),
        &serde_json::json!({ "roomId": slug }),
    )
    .await;
    assert_eq!(status, 409, "second claim: {body}");
    assert_eq!(body["type"], "bakawatch:problem:slug_taken");
    let mut second = h::ws_connect(&e2e, Some(&cookie_b)).await;
    second.send(h::authed_join(Some(&slug))).await.unwrap();
    let joined = h::next_of_type(&mut second, "room:snapshot", TIMEOUT)
        .await
        .expect("second claim joins");
    assert_eq!(joined["roomId"], slug.as_str());
    assert_eq!(joined["payload"]["ownerId"], uid_a.as_str());
    let caps = h::next_of_type(&mut second, "session:capabilities", TIMEOUT)
        .await
        .expect("second capabilities");
    assert_eq!(caps["payload"]["role"], "guest");

    h::cleanup_room(&e2e.store, &random_room).await;
    h::cleanup_room(&e2e.store, &slug).await;
    h::cleanup_user(&e2e.store, &uid_a, &username_a);
    h::cleanup_user(&e2e.store, &uid_b, &username_b);
}
