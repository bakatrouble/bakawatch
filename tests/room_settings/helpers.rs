//! Shared plumbing for the `room_settings` scenarios: room seeding,
//! router mounting, registration, and patch calls.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::Value;
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::Kv;

use bakasync_api::routes::rooms::{RoomsState, router};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::{RegisterOutcome, register_account};
use bakasync_domain::state::{OwnerKind, Participant, Role, add_participant, create_room_state};
use bakasync_store::valkey::keys;

/// Seed one room like the admission path does: state JSON, `room:index`,
/// and the owner's `user:{uid}:rooms` entry for user-owned rooms.
pub(crate) async fn put_room(kv: &Kv, state: &bakasync_domain::state::RoomState) {
    kv.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    )
    .await;
    kv.sadd(keys::room_index(), &state.room_id).await;
    if state.owner_kind == OwnerKind::User {
        kv.sadd(&keys::user_rooms(&state.owner_id), &state.room_id)
            .await;
    }
}

pub(crate) async fn read_room(kv: &Kv, room_id: &str) -> bakasync_domain::state::RoomState {
    let json = kv
        .get(&keys::room_state(room_id))
        .await
        .unwrap_or_else(|| panic!("room {room_id} stored"));
    serde_json::from_str(&json).expect("state parses")
}

pub(crate) fn app(
    rooms: bakasync_store::valkey::Store,
    accounts: SqlStore,
    sessions: &MemoryStore,
) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(RoomsState::new(rooms, accounts)))
        .layer(layer)
}

pub(crate) async fn register(
    sessions: &MemoryStore,
    accounts: &SqlStore,
    username: &str,
) -> (String, String) {
    let uid = match register_account(accounts, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(sessions.clone());
    login_session(&session, &uid).await.unwrap();
    session.save().await.unwrap();
    (
        format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id")),
        uid,
    )
}

pub(crate) async fn patch(
    app: axum::Router,
    room: &str,
    body: Value,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("PATCH")
        .uri(format!("/api/rooms/{room}/settings"))
        .header("content-type", "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let response = app
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 256 * 1024)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("json body")
    };
    (status, body)
}

pub(crate) fn owner_room(owner_uid: &str) -> bakasync_domain::state::RoomState {
    let mut state = create_room_state("room-1", owner_uid, OwnerKind::User, 1);
    add_participant(&mut state, owner_uid, Participant::new(Role::Owner, 1), 1);
    state
}
