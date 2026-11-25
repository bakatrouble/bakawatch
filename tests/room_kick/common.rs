//! Shared harness for the `room_kick` scenarios: room seeding, router
//! mounting, registration, the kick call, and the four-account fixture.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::Value;
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakawatch_api::routes::rooms::{RoomsState, router};
use bakawatch_api::session::SESSION_COOKIE_NAME;
use bakawatch_auth::session::{login_session, test_session};
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role, RoomState};
use bakawatch_store::Store;
use bakawatch_store::accounts::RegisterOutcome;
use bakawatch_store::test_helpers::live_store;

/// Seed one room like the admission path does: the state record, the
/// `room:index` entry, and the owner's `user:{uid}:rooms` entry.
pub(crate) async fn put_room(store: &Store, state: &RoomState) {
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
    let _ = store
        .rooms
        .register_room(bakawatch_store::RoomRegistration {
            slug: &state.room_id,
            owner_id: &state.owner_id,
            owner_kind: state.owner_kind,
            permanent: state.permanent,
            display_name: state.display_name.as_deref(),
            now_ms: state.owner_updated_at,
        })
        .await
        .expect("register room");
}

pub(crate) async fn read_room(store: &Store, room_id: &str) -> RoomState {
    store
        .live
        .get_state(room_id)
        .await
        .expect("read room state")
        .unwrap_or_else(|| panic!("room {room_id} stored"))
}

fn cookie_layer(sessions: &MemoryStore) -> SessionManagerLayer<MemoryStore> {
    SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false)
}

pub(crate) fn app(store: Store, sessions: &MemoryStore) -> axum::Router {
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store)))
        .layer(cookie_layer(sessions))
}

pub(crate) fn app_with_hub(store: Store, sessions: &MemoryStore, hub: RoomHub) -> axum::Router {
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store).with_hub(hub)))
        .layer(cookie_layer(sessions))
}

pub(crate) async fn register(
    sessions: &MemoryStore,
    store: &Store,
    username: &str,
) -> (String, String) {
    let uid = match store
        .accounts
        .create_account(username, "hash")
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

pub(crate) async fn kick(
    app: axum::Router,
    room: &str,
    target: &str,
    body: Value,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(format!("/api/rooms/{room}/participants/{target}/kick"))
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

/// Owner, one moderator, two guests in `room-1`. The moderator and both
/// guests have session accounts so each can act as itself.
pub(crate) struct Fixture {
    pub(crate) sessions: MemoryStore,
    pub(crate) store: Store,
    pub(crate) owner: (String, String),
    pub(crate) moderator: (String, String),
    pub(crate) guest: (String, String),
    pub(crate) other_guest: (String, String),
}

pub(crate) async fn fixture() -> Fixture {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let owner = register(&sessions, &store, "Owner").await;
    let moderator = register(&sessions, &store, "Mod").await;
    let guest = register(&sessions, &store, "Guest").await;
    let other_guest = register(&sessions, &store, "Other").await;

    let mut state = create_room_state("room-1", &owner.1, OwnerKind::User, 1);
    add_participant(&mut state, &owner.1, Participant::new(Role::Owner, 1), 1);
    add_participant(
        &mut state,
        &moderator.1,
        Participant::new(Role::Moderator, 1),
        1,
    );
    add_participant(&mut state, &guest.1, Participant::new(Role::Guest, 1), 1);
    add_participant(
        &mut state,
        &other_guest.1,
        Participant::new(Role::Guest, 1),
        1,
    );
    put_room(&store, &state).await;
    Fixture {
        sessions,
        store,
        owner,
        moderator,
        guest,
        other_guest,
    }
}
