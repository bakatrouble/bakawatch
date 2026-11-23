//! `GET /api/admin/rooms` handler tests against the live store.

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

use bakawatch_api::routes::admin::AdminState;
use bakawatch_api::routes::admin_rooms::list_rooms;
use bakawatch_auth::session_store::ValkeySessionStore;
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_schema::http::ListQuery;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role, RoomState};
use bakawatch_store::Store;
use bakawatch_store::accounts::{RegisterOutcome, register_account};
use bakawatch_store::admin::AdminBackend;
use bakawatch_store::test_helpers::live_store;

/// Persist a room the way the claim path does: state JSON and the room index.
async fn put_room(store: &Store, state: &RoomState) {
    let claimed = store
        .live
        .claim_slug(
            &state.room_id,
            &serde_json::to_string(state).expect("state serializes"),
        )
        .await
        .expect("claim writes");
    assert!(claimed, "fresh slug claims");
    let _ = bakawatch_store::RoomRegistry::register_room(
        &store.rooms,
        bakawatch_store::RoomRegistration {
            slug: &state.room_id,
            owner_id: &state.owner_id,
            owner_kind: state.owner_kind,
            permanent: state.permanent,
            display_name: state.display_name.as_deref(),
            now_ms: state.owner_updated_at,
        },
    )
    .await
    .expect("register room");
}

/// A room index entry whose durable row is gone (a deleted-but-indexed
/// room): claim it, then drop only the SQL row.
async fn index_ghost(store: &Store, room_id: &str) {
    let state = create_room_state(room_id, "u1", OwnerKind::User, 1000);
    let claimed = store
        .live
        .claim_slug(
            room_id,
            &serde_json::to_string(&state).expect("state serializes"),
        )
        .await
        .expect("ghost claim writes");
    assert!(claimed, "fresh ghost slug claims");
    bakawatch_store::RoomRegistry::remove_room(&store.rooms, room_id)
        .await
        .expect("ghost row deletes");
}

/// A fresh live store and an admin session.
async fn admin_backend() -> (Store, tower_sessions::Session) {
    let store = live_store().await;
    let uid = match register_account(&store.accounts, "Root", "hash")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    AdminBackend::set_site_role(&store.admin, &uid, "admin")
        .await
        .unwrap();
    let session = test_session(ValkeySessionStore::new(store.sessions.clone()));
    login_session(&session, &uid).await.unwrap();
    (store, session)
}

async fn user_session(store: &Store) -> tower_sessions::Session {
    let uid = match register_account(&store.accounts, "Guest", "hash")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(ValkeySessionStore::new(store.sessions.clone()));
    login_session(&session, &uid).await.unwrap();
    session
}

async fn call(
    store: Store,
    session: tower_sessions::Session,
    limit: u64,
    offset: u64,
) -> (StatusCode, Value) {
    let sessions = ValkeySessionStore::new(store.sessions.clone());
    let state = AdminState::new(store, sessions);
    let response = list_rooms(State(state), session, Query(ListQuery { limit, offset })).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}

#[tokio::test]
async fn no_session_is_401() {
    let (store, _) = admin_backend().await;
    put_room(
        &store,
        &create_room_state("a-room", "u1", OwnerKind::User, 1000),
    )
    .await;
    let session = test_session(ValkeySessionStore::new(store.sessions.clone()));
    let (status, body) = call(store, session, 50, 0).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthenticated");
}

#[tokio::test]
async fn non_admin_is_403() {
    let (store, _) = admin_backend().await;
    put_room(
        &store,
        &create_room_state("a-room", "u1", OwnerKind::User, 1000),
    )
    .await;
    let session = user_session(&store).await;
    let (status, body) = call(store, session, 50, 0).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn pages_total_and_sorts_by_slug() {
    let (store, session) = admin_backend().await;
    for slug in ["c-room", "a-room", "b-room"] {
        put_room(
            &store,
            &create_room_state(slug, "owner-1", OwnerKind::User, 1000),
        )
        .await;
    }
    index_ghost(&store, "ghost-room").await;
    let (status, body) = call(store.clone(), session.clone(), 2, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 3, "ghost index entry is skipped");
    let slugs: Vec<&str> = body["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, vec!["a-room", "b-room"]);
    let (status, body) = call(store, session, 2, 2).await;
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
    let (store, session) = admin_backend().await;
    put_room(
        &store,
        &create_room_state("a-room", "u1", OwnerKind::User, 1000),
    )
    .await;
    let (status, body) = call(store.clone(), session.clone(), 500, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(body["rooms"].as_array().unwrap().len(), 1);
    let (status, body) = call(store, session, 50, 99).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    assert_eq!(
        body["rooms"].as_array().unwrap().as_slice(),
        [] as [Value; 0]
    );
}

#[tokio::test]
async fn missing_state_only_gives_empty_list() {
    let (store, session) = admin_backend().await;
    index_ghost(&store, "ghost-room").await;
    let (status, body) = call(store, session, 50, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::json!({ "rooms": [], "total": 0 }));
}

#[tokio::test]
async fn row_shape_matches_the_contract() {
    let (store, session) = admin_backend().await;
    let mut saved = create_room_state(
        "my-room",
        "owner-9",
        OwnerKind::Anonymous,
        1_700_000_000_111,
    );
    bakawatch_realtime::room::state::add_participant(
        &mut saved,
        "owner-9",
        Participant::new(Role::Owner, 1_700_000_000_112),
        1_700_000_000_112,
    );
    bakawatch_realtime::room::state::add_participant(
        &mut saved,
        "guest-1",
        Participant::new(Role::Guest, 1_700_000_000_113),
        1_700_000_000_113,
    );
    put_room(&store, &saved).await;
    let (status, body) = call(store, session, 50, 0).await;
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
