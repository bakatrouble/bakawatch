//! `ALLOW_ANONYMOUS=false`: anonymous creation is rejected with
//! `create_forbidden`, while joining an existing room stays open.
//!
//! Needs live Valkey: `VALKEY_TEST_URL=redis://127.0.0.1:<port>
//! cargo test --test e2e -- --ignored`
//! (start Valkey with
//! `docker run -d --rm -p 127.0.0.1:<port>:6379 valkey/valkey:9.1-alpine`).

use std::time::Duration;

use futures_util::SinkExt as _;

use super::harness as h;

const TIMEOUT: Duration = Duration::from_secs(10);

#[tokio::test]
async fn anonymous_create_forbidden_but_join_allowed() {
    let e2e = h::spawn(false).await;
    let tag = h::unique_tag();

    // 1. Anonymous creation over REST is refused, and a join of a missing
    // room is refused too: nothing is created.
    let (status, body) = h::post_create_room(
        &e2e,
        None,
        &serde_json::json!({ "identity": { "userId": "anon-a", "userSecret": "secret-a" } }),
    )
    .await;
    assert_eq!(status, 403, "anonymous create: {body}");
    assert_eq!(body["type"], "bakawatch:problem:create_forbidden");
    let mut anon = h::ws_connect(&e2e, None).await;
    anon.send(h::anon_join(
        Some(&format!("ghost-{tag}")),
        "anon-a",
        "secret-a",
    ))
    .await
    .unwrap();
    let rejected = h::next_of_type(&mut anon, "room:join:rejected", TIMEOUT)
        .await
        .expect("join of a missing room must be rejected");
    assert_eq!(rejected["payload"]["reason"], "room_not_found");

    // 2. A logged-in user creates the room with a custom slug.
    let slug = format!("gate-{tag}");
    let username = format!("e2egate{tag}");
    let (uid, cookie) = h::register(&e2e, &username).await;
    h::create_room(&e2e, &cookie, Some(&slug)).await;
    let mut owner = h::ws_connect(&e2e, Some(&cookie)).await;
    owner.send(h::authed_join(Some(&slug))).await.unwrap();
    let snapshot = h::next_of_type(&mut owner, "room:snapshot", TIMEOUT)
        .await
        .expect("owner snapshot");
    assert_eq!(snapshot["roomId"], slug.as_str());
    assert_eq!(snapshot["payload"]["owners"][0], uid.as_str());

    // 3. An anonymous socket joins the existing room: allowed.
    let mut guest = h::ws_connect(&e2e, None).await;
    guest
        .send(h::anon_join(Some(&slug), "anon-b", "secret-b"))
        .await
        .unwrap();
    let joined = h::next_of_type(&mut guest, "room:snapshot", TIMEOUT)
        .await
        .expect("anonymous join of an existing room must succeed");
    assert_eq!(joined["roomId"], slug.as_str());
    let caps = h::next_of_type(&mut guest, "session:capabilities", TIMEOUT)
        .await
        .expect("guest capabilities");
    assert_eq!(caps["payload"]["role"], "guest");

    h::cleanup_room(&e2e.store, &slug).await;
    h::cleanup_user(&e2e.store, &uid, &username);
}
