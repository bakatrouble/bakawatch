//! Call plumbing shared by the `my_rooms` scenarios: register an account
//! and drive the handler directly.

use axum::http::StatusCode;
use serde_json::Value;
use tower_sessions::{MemoryStore, Session};

use bakasync_api::auth::accounts::{RegisterOutcome, register_account};
use bakasync_api::auth::sessions::{login_session, test_session};
use bakasync_api::routes::rest::my_rooms::{MyRoomsState, list_my_rooms};

use super::backend::FakeMyRoomsBackend;

pub(crate) async fn account_in(backend: &FakeMyRoomsBackend, username: &str) -> (Session, String) {
    let uid = match register_account(backend, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (session, uid)
}

pub(crate) async fn call(backend: FakeMyRoomsBackend, session: Session) -> (StatusCode, Value) {
    let state = MyRoomsState::new(backend);
    let response = list_my_rooms(axum::extract::State(state), session).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}
