//! Link flows over HTTP: attaching an identity without touching the
//! account, the cross-account conflict, and the session requirement.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_auth::test_helpers::{FakeIdp, spawn_idp};
use bakawatch_store::test_helpers::live_store;

use super::common::{http_get, http_json, link_flow, oidc_config, register, test_app};

#[tokio::test]
async fn link_attaches_identity_without_changing_the_account() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "link-sub-1".to_owned();
    idp.inner.lock().unwrap().preferred_username = Some("SomeoneElse".to_owned());
    let issuer = spawn_idp(idp.clone()).await;

    let store = live_store().await;
    let sessions = MemoryStore::default();
    let app = test_app(store.clone(), &sessions, oidc_config(&issuer));

    let (uid, cookie) = register(app.clone(), "Alice").await;
    // An admin linking OIDC must stay an admin: the link changes nothing
    // but the identity rows.
    store
        .admin
        .set_site_role(&uid, bakawatch_schema::room::SiteRole::Admin)
        .await
        .unwrap();

    let (status, body) = link_flow(app.clone(), &sessions, &idp, &cookie).await;
    assert_eq!(status, StatusCode::OK, "link callback: {body}");
    assert_eq!(body["uid"], json!(uid));
    assert_eq!(body["username"], json!("Alice"));
    assert_eq!(body["siteRole"], json!("admin"));

    let row = store
        .accounts
        .find_by_uid(&uid)
        .await
        .unwrap()
        .expect("row exists");
    assert_eq!(row.username, "Alice");
    assert_eq!(row.site_role, bakawatch_schema::room::SiteRole::Admin);
    assert!(row.has_password, "password untouched");
    assert_eq!(
        store
            .identities
            .lookup_identity("oidc", "link-sub-1")
            .await
            .unwrap(),
        Some(uid.clone())
    );
    assert!(
        store
            .identities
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

    let store = live_store().await;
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
        store
            .identities
            .lookup_identity("oidc", "shared-sub")
            .await
            .unwrap(),
        Some(alice_uid)
    );
    assert!(
        !store
            .identities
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

    let store = live_store().await;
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
