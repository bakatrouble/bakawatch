//! `PUT /api/rooms/{id}/participants/{userId}/role` through the public
//! router (mirrors the `PATCH /api/rooms/{id}/settings` coverage in
//! `tests/room_settings.rs`, driven via `oneshot` with a real
//! `SessionManagerLayer` over `MemoryStore`).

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
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_store::Store;
use bakawatch_store::accounts::RegisterOutcome;
use bakawatch_store::test_helpers::live_store;

/// Seed one room like the admission path does: the state record, the
/// `room:index` entry, and the owner's `user:{uid}:rooms` entry for
/// user-owned rooms.
async fn put_room(store: &Store, state: &bakawatch_schema::room::RoomState) {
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

async fn read_room(store: &Store, room_id: &str) -> bakawatch_schema::room::RoomState {
    store
        .live
        .get_state(room_id)
        .await
        .expect("read room state")
        .unwrap_or_else(|| panic!("room {room_id} stored"))
}

fn app(store: Store, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store)))
        .layer(layer)
}

fn app_with_hub(store: Store, sessions: &MemoryStore, hub: RoomHub) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store).with_hub(hub)))
        .layer(layer)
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

async fn put_role(
    app: axum::Router,
    room: &str,
    target: &str,
    body: Value,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("PUT")
        .uri(format!("/api/rooms/{room}/participants/{target}/role"))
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

fn owner_room_with_guest(owner_uid: &str, guest_uid: &str) -> bakawatch_schema::room::RoomState {
    let mut state = create_room_state("room-1", owner_uid, OwnerKind::User, 1);
    add_participant(&mut state, owner_uid, Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, guest_uid, Participant::new(Role::Guest, 1), 1);
    state
}

#[tokio::test]
async fn owner_promotes_guest_and_fans_out_snapshot_and_admission() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let hub = RoomHub::new(store.clone());
    let mut rx = hub.subscribe();
    let (status, body) = put_role(
        app_with_hub(store.clone(), &sessions, hub),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");
    assert_eq!(body["participants"][&guest_uid]["role"], "moderator");
    assert_eq!(
        read_room(&store, "room-1").await.participants[&guest_uid].role,
        Role::Moderator
    );
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event.value);
    }
    assert_eq!(
        events.len(),
        3,
        "snapshot, admission_changed, and the target's capabilities"
    );
    assert_eq!(events[0]["type"], "room:snapshot");
    assert_eq!(
        events[0]["payload"]["participants"][&guest_uid]["role"],
        "moderator"
    );
    assert_eq!(events[1]["type"], "room:admission:changed");
    assert_eq!(events[2]["type"], "session:capabilities");
}

#[tokio::test]
async fn owner_cannot_change_their_own_entry() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        &owner_uid,
        json!({ "role": "guest" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "cannot_change_owner");
    assert_eq!(
        read_room(&store, "room-1").await.participants[&owner_uid].role,
        Role::Owner
    );
}

#[tokio::test]
async fn unknown_target_nacks_target_not_in_room() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "nobody",
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "target_not_in_room");
}

#[tokio::test]
async fn bad_roles_nack_invalid_payload() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    // `owner` parses but is never assignable by role edit.
    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        &guest_uid,
        json!({ "role": "owner" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "invalid_payload");

    // Unknown strings, missing roles, and non-object bodies fail the shape.
    for body in [
        json!({ "role": "superadmin" }),
        json!({}),
        json!({ "role": 42 }),
        json!("moderator"),
    ] {
        let (status, response) = put_role(
            app(store.clone(), &sessions),
            "room-1",
            &guest_uid,
            body.clone(),
            Some(&cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "rejected {body}");
        assert_eq!(response["error"], "invalid_payload");
    }
    assert_eq!(
        read_room(&store, "room-1").await.participants[&guest_uid].role,
        Role::Guest
    );
}

#[tokio::test]
async fn non_owner_sessions_cannot_change_roles() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (owner_cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (mod_cookie, mod_uid) = register(&sessions, &store, "Mod").await;
    let (guest_cookie, guest_uid) = register(&sessions, &store, "Guest").await;

    let mut state = owner_room_with_guest(&owner_uid, &guest_uid);
    add_participant(
        &mut state,
        &mod_uid,
        Participant::new(Role::Moderator, 1),
        1,
    );
    put_room(&store, &state).await;

    // Moderators and guests both read `unauthorized`.
    for cookie in [&mod_cookie, &guest_cookie] {
        let (status, body) = put_role(
            app(store.clone(), &sessions),
            "room-1",
            &guest_uid,
            json!({ "role": "moderator" }),
            Some(cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "unauthorized");
    }
    // No identity at all is `forbidden`, like the delete path.
    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
    assert_eq!(
        read_room(&store, "room-1").await.participants[&guest_uid].role,
        Role::Guest
    );
    let _ = owner_cookie;
}

#[tokio::test]
async fn anonymous_owner_uses_the_browser_kept_pair() {
    let sessions = MemoryStore::default();
    let store = live_store().await;

    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "anon-2", Participant::new(Role::Guest, 1), 1);
    put_room(&store, &state).await;
    store
        .live
        .set_identity_hash("room-1", "anon-1", &hash_secret("anon-secret").unwrap())
        .await
        .expect("identity hash");
    store
        .live
        .set_identity_hash("room-1", "anon-2", &hash_secret("guest-secret").unwrap())
        .await
        .expect("identity hash");

    let pair = json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"}, "role": "moderator" });
    let (status, _) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "anon-2",
        pair,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        read_room(&store, "room-1").await.participants["anon-2"].role,
        Role::Moderator
    );

    // A wrong secret never reaches the role decision.
    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "anon-2",
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "role": "guest" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    assert_eq!(
        read_room(&store, "room-1").await.participants["anon-2"].role,
        Role::Moderator
    );

    // A verified non-owner still reads `unauthorized`.
    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "room-1",
        "anon-2",
        json!({ "identity": {"userId": "anon-2", "userSecret": "guest-secret"}, "role": "moderator" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
}

#[tokio::test]
async fn role_change_is_logged_and_sent_to_the_target_as_capabilities() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (_, guest_uid) = register(&sessions, &store, "Guest").await;

    put_room(&store, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let hub = RoomHub::new(store.clone());
    let mut rx = hub.subscribe();
    let (status, _) = put_role(
        app_with_hub(store.clone(), &sessions, hub),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let stored = read_room(&store, "room-1").await;
    let entry = stored.action_log.last().expect("role change logged");
    assert_eq!(entry.action, "participant.role");
    assert_eq!(entry.actor_id.as_deref(), Some(owner_uid.as_str()));
    let detail = entry.detail.as_ref().expect("detail");
    assert_eq!(detail["targetId"], guest_uid);
    assert_eq!(detail["role"], "moderator");

    let mut capabilities = None;
    while let Ok(event) = rx.try_recv() {
        if event.value["type"] == "session:capabilities" {
            capabilities = Some(event);
        }
    }
    let capabilities = capabilities.expect("capabilities sent to the target");
    assert_eq!(capabilities.room_id.as_deref(), Some("room-1"));
    assert_eq!(
        capabilities.target_user_id.as_deref(),
        Some(guest_uid.as_str())
    );
    assert_eq!(capabilities.value["payload"]["role"], "moderator");
    assert_eq!(capabilities.value["payload"]["canMutate"], true);
}

#[tokio::test]
async fn unknown_room_nacks_room_not_found() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, _) = register(&sessions, &store, "Owner").await;

    let (status, body) = put_role(
        app(store.clone(), &sessions),
        "missing-room",
        "anyone",
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "room_not_found");
}
