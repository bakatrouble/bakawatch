//! Shared plumbing for the `room_settings` scenarios: room seeding,
//! router mounting, registration, and patch calls.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::Value;
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakawatch_api::routes::rooms::{RoomsState, router};
use bakawatch_api::session::layer::SESSION_COOKIE_NAME;
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_store::Store;
use bakawatch_store::accounts::{RegisterOutcome, register_account};

/// Seed one room like the admission path does: the state record, the
/// `room:index` entry, and the owner's `user:{uid}:rooms` entry for
/// user-owned rooms.
pub(crate) async fn put_room(store: &Store, state: &bakawatch_schema::room::RoomState) {
    store
        .live
        .release_slug(&state.room_id)
        .await
        .expect("release previous record");
    let json = serde_json::to_string(state).expect("state serializes");
    let claimed = store
        .live
        .claim_slug(&state.room_id, &json)
        .await
        .expect("claim slug");
    assert!(claimed, "slug is free for the fixture room");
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

pub(crate) async fn has_state(store: &Store, room_id: &str) -> bool {
    store
        .live
        .get_state(room_id)
        .await
        .expect("read room state")
        .is_some()
}

pub(crate) async fn read_room(store: &Store, room_id: &str) -> bakawatch_schema::room::RoomState {
    store
        .live
        .get_state(room_id)
        .await
        .expect("read room state")
        .unwrap_or_else(|| panic!("room {room_id} stored"))
}

pub(crate) fn app(store: Store, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store)))
        .layer(layer)
}

pub(crate) async fn register(
    sessions: &MemoryStore,
    store: &Store,
    username: &str,
) -> (String, String) {
    let uid = match register_account(&store.accounts, username, "hash")
        .await
        .unwrap()
    {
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

pub(crate) fn owner_room(owner_uid: &str) -> bakawatch_schema::room::RoomState {
    let mut state = create_room_state("room-1", owner_uid, OwnerKind::User, 1);
    add_participant(&mut state, owner_uid, Participant::new(Role::Owner, 1), 1);
    state
}
