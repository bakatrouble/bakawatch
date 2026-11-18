//! OIDC link/unlink (A03): link attaches a verified identity to the
//! logged-in session user (409 on cross-account conflict), unlink drops it
//! unless it is the last login method, and both routes need a session.

mod common;

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakasync::auth::accounts::AccountStore;
use bakasync::auth::oidc_identity::OidcStore;
use bakasync::auth::oidc_link::{
    LinkOutcome, OidcLinkStore, UnlinkOutcome, save_link_for, take_link_for,
};
use bakasync::auth::sessions::test_session;
use bakasync::routes::admin_store::AdminBackend;

use common::{
    FakeIdp, KevyStore, http_get, http_json, link_flow, oidc_config, oidc_login, register,
    spawn_idp, test_app,
};

#[tokio::test]
async fn link_marker_is_one_time() {
    let session = test_session(MemoryStore::default());
    assert_eq!(take_link_for(&session).await, None);
    save_link_for(&session, "u1").await.unwrap();
    assert_eq!(take_link_for(&session).await.as_deref(), Some("u1"));
    assert_eq!(take_link_for(&session).await, None);
}

#[tokio::test]
async fn store_link_reports_conflict_then_unlink() {
    let store = KevyStore::default();
    assert_eq!(
        store.link_identity("oidc", "s1", "u1").await.unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(
        store.link_identity("oidc", "s1", "u1").await.unwrap(),
        LinkOutcome::AlreadyLinked
    );
    assert_eq!(
        store.link_identity("oidc", "s1", "u2").await.unwrap(),
        LinkOutcome::Conflict
    );
    assert_eq!(
        store.unlink_identity("oidc", "u9").await.unwrap(),
        UnlinkOutcome::NoLink
    );
    assert_eq!(
        store.unlink_identity("oidc", "u1").await.unwrap(),
        UnlinkOutcome::Removed
    );
    assert_eq!(
        store.unlink_identity("oidc", "u1").await.unwrap(),
        UnlinkOutcome::NoLink
    );
}

#[tokio::test]
async fn link_attaches_identity_without_changing_the_account() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "link-sub-1".to_owned();
    idp.inner.lock().unwrap().preferred_username = Some("SomeoneElse".to_owned());
    let issuer = spawn_idp(idp.clone()).await;

    let store = KevyStore::default();
    let sessions = MemoryStore::default();
    let app = test_app(store.clone(), &sessions, oidc_config(&issuer));

    let (uid, cookie) = register(app.clone(), "Alice").await;
    // An admin linking OIDC must stay an admin: the link changes nothing
    // but the identity rows.
    AdminBackend::set_site_role(&store, &uid, "admin")
        .await
        .unwrap();

    let (status, body) = link_flow(app.clone(), &sessions, &idp, &cookie).await;
    assert_eq!(status, StatusCode::OK, "link callback: {body}");
    assert_eq!(body["uid"], json!(uid));
    assert_eq!(body["username"], json!("Alice"));
    assert_eq!(body["siteRole"], json!("admin"));

    let row = store.load_account(&uid).await.unwrap().expect("row exists");
    assert_eq!(row.username, "Alice");
    assert_eq!(row.site_role, "admin");
    assert!(!row.password_hash.is_empty(), "password untouched");
    assert_eq!(
        store.lookup_identity("oidc", "link-sub-1").await.unwrap(),
        Some(uid.clone())
    );
    assert!(
        store
            .load_identities(&uid)
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );

    // Relinking the same identity is idempotent, not a conflict.
    let (status, _) = link_flow(app, &sessions, &idp, &cookie).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn link_conflict_is_409_for_a_second_account() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "shared-sub".to_owned();
    let issuer = spawn_idp(idp.clone()).await;

    let store = KevyStore::default();
    let sessions = MemoryStore::default();
    let app = test_app(store.clone(), &sessions, oidc_config(&issuer));

    let (alice_uid, alice_cookie) = register(app.clone(), "Alice").await;
    let (status, _) = link_flow(app.clone(), &sessions, &idp, &alice_cookie).await;
    assert_eq!(status, StatusCode::OK);

    let (bob_uid, bob_cookie) = register(app.clone(), "Bob").await;
    let (status, body) = link_flow(app, &sessions, &idp, &bob_cookie).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], json!("identity_already_linked"));

    // Alice keeps the link; Bob gains nothing.
    assert_eq!(
        store.lookup_identity("oidc", "shared-sub").await.unwrap(),
        Some(alice_uid)
    );
    assert!(
        !store
            .load_identities(&bob_uid)
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );
}

#[tokio::test]
async fn link_and_unlink_require_a_session() {
    let idp = FakeIdp::default();
    let issuer = spawn_idp(idp.clone()).await;

    let store = KevyStore::default();
    let sessions = MemoryStore::default();
    let app = test_app(store, &sessions, oidc_config(&issuer));

    let (status, _, _, body) = http_get(app.clone(), "/api/auth/oidc/link", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], json!("unauthenticated"));

    let (status, _, _, body) = http_json(
        app,
        "DELETE",
        "/api/auth/oidc/link?provider=oidc",
        None,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], json!("unauthenticated"));
}

#[tokio::test]
async fn unlink_refused_as_last_login_method() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "oidc-only-sub".to_owned();
    let issuer = spawn_idp(idp.clone()).await;

    let store = KevyStore::default();
    let sessions = MemoryStore::default();
    let app = test_app(store.clone(), &sessions, oidc_config(&issuer));

    let (uid, cookie) = oidc_login(app.clone(), &sessions, &idp).await;
    let (status, _, _, body) = http_json(
        app,
        "DELETE",
        "/api/auth/oidc/link?provider=oidc",
        Some(&cookie),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("last_login_method"));

    // The link survives the refusal.
    assert_eq!(
        store
            .lookup_identity("oidc", "oidc-only-sub")
            .await
            .unwrap(),
        Some(uid)
    );
}

#[tokio::test]
async fn unlink_allowed_when_a_local_password_exists() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "linked-sub".to_owned();
    let issuer = spawn_idp(idp.clone()).await;

    let store = KevyStore::default();
    let sessions = MemoryStore::default();
    let app = test_app(store.clone(), &sessions, oidc_config(&issuer));

    let (uid, cookie) = register(app.clone(), "Carol").await;
    let (status, _) = link_flow(app.clone(), &sessions, &idp, &cookie).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _, body) = http_json(
        app.clone(),
        "DELETE",
        "/api/auth/oidc/link?provider=oidc",
        Some(&cookie),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "unlink: {body}");
    assert_eq!(body, json!({ "ok": true }));

    assert_eq!(
        store.lookup_identity("oidc", "linked-sub").await.unwrap(),
        None
    );
    assert!(
        !store
            .load_identities(&uid)
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );
    let row = store.load_account(&uid).await.unwrap().expect("row kept");
    assert_eq!(row.username, "Carol");
    assert!(!row.password_hash.is_empty(), "password login remains");

    // Unlinking again reports the missing link.
    let (status, _, _, body) = http_json(
        app,
        "DELETE",
        "/api/auth/oidc/link?provider=oidc",
        Some(&cookie),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], json!("identity_not_linked"));
}

#[tokio::test]
async fn unlink_body_provider_and_unknown_provider() {
    let idp = FakeIdp::default();
    let issuer = spawn_idp(idp.clone()).await;

    let store = KevyStore::default();
    let sessions = MemoryStore::default();
    let app = test_app(store, &sessions, oidc_config(&issuer));

    let (_, cookie) = register(app.clone(), "Dave").await;

    // A JSON body carries the provider instead of the query string; Dave
    // has no link, so this is a 404 for the missing identity.
    let (status, _, _, body) = http_json(
        app.clone(),
        "DELETE",
        "/api/auth/oidc/link",
        Some(&cookie),
        json!({ "provider": "oidc" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], json!("identity_not_linked"));

    // An unknown provider label is rejected before any store lookup.
    for uri in [
        "/api/auth/oidc/link?provider=keycloak",
        "/api/auth/oidc/link?provider=",
    ] {
        let (status, _, _, body) =
            http_json(app.clone(), "DELETE", uri, Some(&cookie), json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "uri: {uri}");
        assert_eq!(body["error"], json!("unknown_provider"));
    }
}

#[tokio::test]
async fn unlink_removes_only_the_caller_identity() {
    let store = KevyStore::default();
    assert_eq!(
        store.link_identity("oidc", "sub-1", "u1").await.unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(
        store.link_identity("oidc", "sub-2", "u2").await.unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(
        store.unlink_identity("oidc", "u1").await.unwrap(),
        UnlinkOutcome::Removed
    );

    // u1's identity row and reverse-index member are gone.
    assert_eq!(store.lookup_identity("oidc", "sub-1").await.unwrap(), None);
    assert!(
        store
            .set_members(&bakasync::store::keys::user_oidc_index("u1"))
            .is_empty()
    );
    assert!(
        !store
            .load_identities("u1")
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );

    // u2's link is untouched: row, index member, and login method remain.
    assert_eq!(
        store.lookup_identity("oidc", "sub-2").await.unwrap(),
        Some("u2".to_owned())
    );
    assert_eq!(
        store.set_members(&bakasync::store::keys::user_oidc_index("u2")),
        vec!["user:identity:oidc:sub-2".to_owned()]
    );
    assert!(
        store
            .load_identities("u2")
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );
}

/// Live-Valkey unlink through the `user:{uid}:oidc` reverse index.
/// Ignored by default; run with e.g.:
/// `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test --test oidc_link -- --ignored`
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_unlink_uses_reverse_index() {
    use bakasync::store::{Store, keys};

    let url = std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
    let store = Store::connect(&url).await.expect("connect to Valkey");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let (uid_a, sub_a) = (format!("u-a-{stamp}"), format!("s-a-{stamp}"));
    let (uid_b, sub_b) = (format!("u-b-{stamp}"), format!("s-b-{stamp}"));

    for (sub, uid) in [(&sub_a, &uid_a), (&sub_b, &uid_b)] {
        assert_eq!(
            store.link_identity("oidc", sub, uid).await.expect("link"),
            LinkOutcome::Linked
        );
    }
    assert_eq!(
        store
            .unlink_identity("oidc", &uid_a)
            .await
            .expect("unlink a"),
        UnlinkOutcome::Removed
    );

    assert_eq!(
        store
            .lookup_identity("oidc", &sub_a)
            .await
            .expect("lookup a"),
        None
    );
    assert!(
        store
            .smembers(&keys::user_oidc_index(&uid_a))
            .await
            .expect("index a")
            .is_empty()
    );
    assert_eq!(
        store
            .lookup_identity("oidc", &sub_b)
            .await
            .expect("lookup b"),
        Some(uid_b.clone())
    );
    assert_eq!(
        store
            .smembers(&keys::user_oidc_index(&uid_b))
            .await
            .expect("index b"),
        vec![keys::user_identity("oidc", &sub_b)]
    );
    assert_eq!(
        store
            .unlink_identity("oidc", &uid_b)
            .await
            .expect("cleanup b"),
        UnlinkOutcome::Removed
    );
}
