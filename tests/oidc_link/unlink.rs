//! Unlink flows over HTTP: the last-login-method refusal, unlinking when a
//! local password remains, and provider selection.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakawatch_auth::test_helpers::{FakeIdp, spawn_idp};
use bakawatch_store::test_helpers::live_store;

use super::common::{http_json, link_flow, oidc_config, oidc_login, register, test_app};

#[tokio::test]
async fn unlink_refused_as_last_login_method() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "oidc-only-sub".to_owned();
    let issuer = spawn_idp(idp.clone()).await;

    let store = live_store().await;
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
            .identities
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

    let store = live_store().await;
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
        store
            .identities
            .lookup_identity("oidc", "linked-sub")
            .await
            .unwrap(),
        None
    );
    assert!(
        !store
            .identities
            .load_identities(&uid)
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );
    let row = store
        .accounts
        .find_by_uid(&uid)
        .await
        .unwrap()
        .expect("row kept");
    assert_eq!(row.username, "Carol");
    assert!(row.has_password, "password login remains");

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

    let store = live_store().await;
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
