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

#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored (valkey/valkey:9.1-alpine)"]
#[tokio::test]
async fn slug_rules_random_custom_and_second_claim() {
    let e2e = h::spawn(true).await;
    let tag = h::unique_tag();

    // 1. Anonymous creation with a random slug works.
    let mut anon = h::ws_connect(&e2e, None).await;
    anon.send(h::anon_join(None, "anon-r", "secret-r"))
        .await
        .unwrap();
    let created = h::next_of_type(&mut anon, "room:snapshot", TIMEOUT)
        .await
        .expect("anonymous random create must succeed");
    let random_room = created["roomId"].as_str().expect("room id").to_owned();
    assert!(
        bakasync::realtime::slugs::is_valid_slug(&random_room),
        "random slug {random_room} must match the charset"
    );

    // 2. An anonymous custom slug is rejected (login required to choose).
    let mut anon2 = h::ws_connect(&e2e, None).await;
    let wanted = format!("wanted-{tag}");
    anon2
        .send(h::anon_join(Some(&wanted), "anon-c", "secret-c"))
        .await
        .unwrap();
    let rejected = h::next_of_type(&mut anon2, "room:join:rejected", TIMEOUT)
        .await
        .expect("anonymous custom slug must be rejected");
    assert_eq!(rejected["payload"]["reason"], "custom_slug_requires_login");

    // 3. A logged-in user claims the custom slug and owns the room.
    let slug = format!("claim-{tag}");
    let username_a = format!("e2eclaima{tag}");
    let (uid_a, cookie_a) = h::register(&e2e, &username_a).await;
    let mut owner = h::ws_connect(&e2e, Some(&cookie_a)).await;
    owner.send(h::authed_join(Some(&slug))).await.unwrap();
    let snapshot = h::next_of_type(&mut owner, "room:snapshot", TIMEOUT)
        .await
        .expect("custom claim snapshot");
    assert_eq!(snapshot["roomId"], slug.as_str());
    assert_eq!(snapshot["payload"]["ownerId"], uid_a.as_str());

    // 4. A second registration for the same slug loses (first claim wins).
    {
        use bakasync::realtime::state::OwnerKind;
        use bakasync::storage::{RoomRegistration, RoomRegistry};
        let second = e2e
            .store
            .register_room(RoomRegistration {
                slug: &slug,
                owner_id: &uid_a,
                owner_kind: OwnerKind::User,
                permanent: true,
                display_name: None,
                now_ms: 1,
            })
            .await
            .expect("second register");
        assert!(second.is_none(), "second claim must lose");
    }

    // 5. A second WS claim joins the existing room as guest (no reject).
    let username_b = format!("e2eclaimb{tag}");
    let (uid_b, cookie_b) = h::register(&e2e, &username_b).await;
    assert_ne!(uid_a, uid_b);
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
    h::cleanup_user(&e2e.store, &uid_a, &username_a).await;
    h::cleanup_user(&e2e.store, &uid_b, &username_b).await;
}
