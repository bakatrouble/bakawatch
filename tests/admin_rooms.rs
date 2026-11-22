//! `GET /api/admin/rooms` handler tests against the live Valkey and an
//! in-memory SQLite metadata store.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use axum::extract::{Query, State};
use axum::http::StatusCode;
use serde_json::Value;
use tower_sessions::MemoryStore;

use bakasync_api::routes::admin::AdminState;
use bakasync_api::routes::admin_rooms::list_rooms;
use bakasync_api::schema::admin::ListQuery;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::{RegisterOutcome, register_account};
use bakasync_domain::state::{OwnerKind, Participant, Role, RoomState, create_room_state};
use bakasync_store::admin::AdminBackend;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{Kv, LiveValkey, live_sql, live_valkey};
use bakasync_store::valkey::keys;

/// Persist a room the way the claim path does: state JSON and the room index.
async fn put_room(kv: &Kv, state: &RoomState) {
    kv.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    )
    .await;
    kv.sadd(keys::room_index(), &state.room_id).await;
}

/// An index entry with no state behind it (a deleted-but-indexed room).
async fn index_ghost(kv: &Kv, room_id: &str) {
    kv.sadd(keys::room_index(), room_id).await;
}

/// Live Valkey (held for the test), the SQL store on it, and an admin session.
async fn admin_backend() -> (LiveValkey, SqlStore, tower_sessions::Session) {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let uid = match register_account(&backend, "Root", "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    AdminBackend::set_site_role(&backend, &uid, "admin")
        .await
        .unwrap();
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (valkey, backend, session)
}

async fn user_session(backend: &SqlStore) -> tower_sessions::Session {
    let uid = match register_account(backend, "Guest", "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    session
}

async fn call(
    backend: SqlStore,
    session: tower_sessions::Session,
    limit: u64,
    offset: u64,
) -> (StatusCode, Value) {
    let state = AdminState::new(backend, MemoryStore::default());
    let response = list_rooms(State(state), session, Query(ListQuery { limit, offset })).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}

#[tokio::test]
async fn no_session_is_401() {
    let (valkey, backend, _) = admin_backend().await;
    put_room(
        &valkey.kv,
        &create_room_state("a-room", "u1", OwnerKind::User, 1000),
    )
    .await;
    let session = test_session(MemoryStore::default());
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}

#[tokio::test]
async fn non_admin_is_403() {
    let (valkey, backend, _) = admin_backend().await;
    put_room(
        &valkey.kv,
        &create_room_state("a-room", "u1", OwnerKind::User, 1000),
    )
    .await;
    let session = user_session(&backend).await;
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn pages_total_and_sorts_by_slug() {
    let (valkey, backend, session) = admin_backend().await;
    for slug in ["c-room", "a-room", "b-room"] {
        put_room(
            &valkey.kv,
            &create_room_state(slug, "owner-1", OwnerKind::User, 1000),
        )
        .await;
    }
    index_ghost(&valkey.kv, "ghost-room").await;
    let (status, body) = call(backend.clone(), session.clone(), 2, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 3, "ghost index entry is skipped");
    let slugs: Vec<&str> = body["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["a-room", "b-room"]);
    let (status, body) = call(backend, session, 2, 2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 3);
    let slugs: Vec<&str> = body["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["c-room"]);
}

#[tokio::test]
async fn limit_clamps_to_max_and_offset_past_end_is_empty() {
    let (valkey, backend, session) = admin_backend().await;
    put_room(
        &valkey.kv,
        &create_room_state("a-room", "u1", OwnerKind::User, 1000),
    )
    .await;
    let (status, body) = call(backend.clone(), session.clone(), 500, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(body["rooms"].as_array().unwrap().len(), 1);
    let (status, body) = call(backend, session, 50, 99).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(
        body["rooms"].as_array().unwrap().as_slice(),
        [] as [Value; 0]
    );
}

#[tokio::test]
async fn missing_state_only_gives_empty_list() {
    let (valkey, backend, session) = admin_backend().await;
    index_ghost(&valkey.kv, "ghost-room").await;
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::json!({ "rooms": [], "total": 0 }));
}

#[tokio::test]
async fn row_shape_matches_the_contract() {
    let (valkey, backend, session) = admin_backend().await;
    let mut saved = create_room_state(
        "my-room",
        "owner-9",
        OwnerKind::Anonymous,
        1_700_000_000_111,
    );
    bakasync_domain::state::add_participant(
        &mut saved,
        "owner-9",
        Participant::new(Role::Owner, 1_700_000_000_112),
        1_700_000_000_112,
    );
    bakasync_domain::state::add_participant(
        &mut saved,
        "guest-1",
        Participant::new(Role::Guest, 1_700_000_000_113),
        1_700_000_000_113,
    );
    put_room(&valkey.kv, &saved).await;
    let (status, body) = call(backend, session, 50, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(
        body["rooms"],
        serde_json::json!([{
            "id": "my-room",
            "slug": "my-room",
            "ownerId": "owner-9",
            "ownerKind": "anonymous",
            "participantCount": 2,
            "createdAt": 1_700_000_000_111i64,
        }])
    );
}
