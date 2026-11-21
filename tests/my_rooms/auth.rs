//! Who may list rooms: anonymous callers get 401, and disabled accounts
//! lose access.

use axum::http::StatusCode;
use tower_sessions::MemoryStore;

use bakasync_api::auth::sessions::test_session;
use bakasync_store::admin::AdminBackend;

use super::backend::FakeMyRoomsBackend;
use super::helpers::{account_in, call};

#[tokio::test]
async fn anonymous_request_is_401() {
    let backend = FakeMyRoomsBackend::default();
    let (status, body) = call(backend, test_session(MemoryStore::default())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}

#[tokio::test]
async fn disabled_account_is_401() {
    let backend = FakeMyRoomsBackend::default();
    let (session, uid) = account_in(&backend, "Dave").await;
    AdminBackend::set_disabled(&backend.accounts, &uid, true)
        .await
        .unwrap();
    let (status, body) = call(backend, session).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}
