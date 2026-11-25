//! `POST /api/rooms/{id}/participants/{userId}/kick` through the public
//! router (same harness as `tests/room_role.rs`: `oneshot` with a real
//! `SessionManagerLayer` over `MemoryStore`, live Valkey via `live_store`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakawatch_api::routes::rooms::{RoomsState, router};
use bakawatch_api::session::SESSION_COOKIE_NAME;
use bakawatch_auth::session::{login_session, test_session};
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::identity::hash_secret;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role, RoomState};
use bakawatch_store::Store;
use bakawatch_store::accounts::RegisterOutcome;
use bakawatch_store::test_helpers::live_store;

/// Seed one room like the admission path does: the state record, the
/// `room:index` entry, and the owner's `user:{uid}:rooms` entry.
async fn put_room(store: &Store, state: &RoomState) {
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

async fn read_room(store: &Store, room_id: &str) -> RoomState {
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

fn app(store: Store, sessions: &MemoryStore) -> axum::Router {
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store)))
        .layer(cookie_layer(sessions))
}

fn app_with_hub(store: Store, sessions: &MemoryStore, hub: RoomHub) -> axum::Router {
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store).with_hub(hub)))
        .layer(cookie_layer(sessions))
}

async fn register(sessions: &MemoryStore, store: &Store, username: &str) -> (String, String) {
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

async fn kick(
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
struct Fixture {
    sessions: MemoryStore,
    store: Store,
    owner: (String, String),
    moderator: (String, String),
    guest: (String, String),
    other_guest: (String, String),
}

async fn fixture() -> Fixture {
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

#[tokio::test]
async fn owner_kicks_a_guest_and_the_row_and_log_entry_go() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.guest.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");
    assert!(body["participants"].get(&f.guest.1).is_none());

    let stored = read_room(&f.store, "room-1").await;
    assert!(!stored.participants.contains_key(&f.guest.1));
    assert!(stored.participants.contains_key(&f.owner.1));
    let entry = stored.action_log.last().expect("kick logged");
    assert_eq!(entry.action, "participant.kick");
    assert_eq!(entry.actor_id.as_deref(), Some(f.owner.1.as_str()));
    assert_eq!(
        entry.detail.as_ref().expect("detail")["targetId"],
        f.guest.1
    );
}

#[tokio::test]
async fn owner_kicks_a_moderator() {
    let f = fixture().await;
    let (status, _) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.moderator.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.moderator.1)
    );
}

#[tokio::test]
async fn moderator_kicks_a_guest() {
    let f = fixture().await;
    let (status, _) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.guest.1,
        json!({}),
        Some(&f.moderator.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stored = read_room(&f.store, "room-1").await;
    assert!(!stored.participants.contains_key(&f.guest.1));
    let entry = stored.action_log.last().expect("kick logged");
    assert_eq!(entry.actor_id.as_deref(), Some(f.moderator.1.as_str()));
}

#[tokio::test]
async fn moderator_cannot_kick_a_moderator_or_the_owner() {
    let f = fixture().await;
    let second_mod = register(&f.sessions, &f.store, "Mod2").await;
    let mut state = read_room(&f.store, "room-1").await;
    add_participant(
        &mut state,
        &second_mod.1,
        Participant::new(Role::Moderator, 1),
        1,
    );
    put_room(&f.store, &state).await;

    for target in [&second_mod.1, &f.owner.1] {
        let (status, body) = kick(
            app(f.store.clone(), &f.sessions),
            "room-1",
            target,
            json!({}),
            Some(&f.moderator.0),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "target {target}");
        assert_eq!(body["error"], "unauthorized");
    }
    let stored = read_room(&f.store, "room-1").await;
    assert!(stored.participants.contains_key(&second_mod.1));
    assert!(stored.participants.contains_key(&f.owner.1));
}

#[tokio::test]
async fn guests_cannot_kick_anyone() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.other_guest.1,
        json!({}),
        Some(&f.guest.0),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    assert!(
        read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.other_guest.1)
    );
}

#[tokio::test]
async fn owner_cannot_kick_their_own_entry() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.owner.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "cannot_kick_self");
    assert!(
        read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.owner.1)
    );
}

#[tokio::test]
async fn unknown_target_and_unknown_room_are_not_found() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        "nobody",
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "target_not_in_room");

    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-missing",
        &f.guest.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "room_not_found");
}

#[tokio::test]
async fn no_identity_is_forbidden() {
    let f = fixture().await;
    let (status, body) = kick(
        app(f.store.clone(), &f.sessions),
        "room-1",
        &f.guest.1,
        json!({}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
    assert!(
        read_room(&f.store, "room-1")
            .await
            .participants
            .contains_key(&f.guest.1)
    );
}

#[tokio::test]
async fn anonymous_moderator_kicks_with_a_verified_pair() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let mut state = create_room_state("room-1", "anon-owner", OwnerKind::Anonymous, 1);
    add_participant(
        &mut state,
        "anon-owner",
        Participant::new(Role::Owner, 1),
        1,
    );
    add_participant(
        &mut state,
        "anon-mod",
        Participant::new(Role::Moderator, 1),
        1,
    );
    add_participant(
        &mut state,
        "anon-guest",
        Participant::new(Role::Guest, 1),
        1,
    );
    put_room(&store, &state).await;
    store
        .live
        .set_identity_hash("room-1", "anon-mod", &hash_secret("mod-secret").unwrap())
        .await
        .expect("identity hash");

    let (status, body) = kick(
        app(store.clone(), &sessions),
        "room-1",
        "anon-guest",
        json!({ "identity": { "userId": "anon-mod", "userSecret": "wrong" } }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    assert!(
        read_room(&store, "room-1")
            .await
            .participants
            .contains_key("anon-guest")
    );

    let (status, _) = kick(
        app(store.clone(), &sessions),
        "room-1",
        "anon-guest",
        json!({ "identity": { "userId": "anon-mod", "userSecret": "mod-secret" } }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !read_room(&store, "room-1")
            .await
            .participants
            .contains_key("anon-guest")
    );
}

#[tokio::test]
async fn kick_notifies_the_target_then_the_room() {
    let f = fixture().await;
    let hub = RoomHub::new(f.store.clone());
    let mut rx = hub.subscribe();
    let (status, _) = kick(
        app_with_hub(f.store.clone(), &f.sessions, hub),
        "room-1",
        &f.guest.1,
        json!({}),
        Some(&f.owner.0),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    let kicked = events
        .iter()
        .position(|event| event.value["type"] == "room:kicked")
        .expect("room:kicked published");
    let notice = &events[kicked];
    assert_eq!(notice.room_id.as_deref(), Some("room-1"));
    assert_eq!(notice.target_user_id.as_deref(), Some(f.guest.1.as_str()));
    assert_eq!(notice.value["payload"]["roomId"], "room-1");
    // The room-wide snapshot and presence batch come after the notice, so
    // the removed socket has already left the room when they go out.
    for kind in ["room:snapshot", "presence:batch"] {
        let position = events
            .iter()
            .position(|event| event.value["type"] == kind)
            .unwrap_or_else(|| panic!("{kind} published"));
        assert!(position > kicked, "{kind} comes after room:kicked");
        assert!(events[position].target_user_id.is_none());
    }
    let batch = events
        .iter()
        .find(|event| event.value["type"] == "presence:batch")
        .expect("batch");
    let ids: Vec<&str> = batch.value["payload"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .filter_map(|entry| entry["userId"].as_str())
        .collect();
    assert!(!ids.contains(&f.guest.1.as_str()));
}
