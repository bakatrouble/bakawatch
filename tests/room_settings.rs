//! `PATCH /api/rooms/{id}/settings` through the public router (mirrors the
//! `DELETE /api/rooms/{id}` coverage in `tests/room_delete.rs`, now driven
//! via `oneshot` with a real `SessionManagerLayer` over `MemoryStore`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync_api::auth::accounts::{RegisterOutcome, register_account};
use bakasync_api::auth::sessions::{SESSION_COOKIE_NAME, login_session, test_session};
use bakasync_api::routes::rest::rooms::{RoomsState, router};
use bakasync_store::valkey::keys;
use bakasync_ws::realtime::identity::hash_secret;
use bakasync_ws::realtime::state::{
    OwnerKind, Participant, Role, add_participant, create_room_state,
};

mod support;

use support::kevy_store::KevyStore;

/// Seed one room like the admission path does: state JSON, `room:index`,
/// and the owner's `user:{uid}:rooms` entry for user-owned rooms.
fn put_room(store: &KevyStore, state: &bakasync_ws::realtime::state::RoomState) {
    store.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    );
    store.sadd(keys::room_index(), &state.room_id);
    if state.owner_kind == OwnerKind::User {
        store.sadd(&keys::user_rooms(&state.owner_id), &state.room_id);
    }
}

fn read_room(store: &KevyStore, room_id: &str) -> bakasync_ws::realtime::state::RoomState {
    let json = store
        .get(&keys::room_state(room_id))
        .unwrap_or_else(|| panic!("room {room_id} stored"));
    serde_json::from_str(&json).expect("state parses")
}

fn app(rooms: KevyStore, accounts: KevyStore, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    router(RoomsState::new(rooms, accounts)).layer(layer)
}

async fn register(
    sessions: &MemoryStore,
    accounts: &KevyStore,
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

async fn patch(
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

fn owner_room(owner_uid: &str) -> bakasync_ws::realtime::state::RoomState {
    let mut state = create_room_state("room-1", owner_uid, OwnerKind::User, 1);
    add_participant(&mut state, owner_uid, Participant::new(Role::Owner, 1), 1);
    state
}

#[tokio::test]
async fn owner_sets_password_and_response_carries_new_version() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&uid));
    let before = read_room(&rooms, "room-1").room_security.admission_version;

    let (status, body) = patch(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        json!({ "joinPassword": "s3cret-pw" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");
    assert_eq!(body["roomSecurity"]["joinPasswordEnabled"], true);
    assert_eq!(body["roomSecurity"]["admissionVersion"], before + 1);
    assert!(
        read_room(&rooms, "room-1")
            .room_security
            .join_password_enabled
    );
}

#[tokio::test]
async fn owner_clears_password_with_null() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    let mut state = owner_room(&uid);
    state.room_security.join_password_enabled = true;
    put_room(&rooms, &state);

    let (status, _) = patch(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        json!({ "joinPassword": null }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !read_room(&rooms, "room-1")
            .room_security
            .join_password_enabled
    );
}

#[tokio::test]
async fn empty_body_changes_nothing_but_still_checks_auth() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&uid));

    let (status, body) = patch(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        json!({}),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");

    // No identity at all is forbidden, even for `{}`.
    let (status, body) = patch(
        app(rooms.clone(), KevyStore::default(), &sessions),
        "room-1",
        json!({}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn guest_cannot_change_any_field() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (_owner_cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (guest_cookie, _) = register(&sessions, &accounts, "Guest").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&owner_uid));

    for body in [
        json!({ "joinPassword": "nope" }),
        json!({ "joinPassword": null }),
        json!({ "defaultRole": "moderator" }),
        json!({ "youtubeIframe": true }),
        json!({ "displayName": "Hijack" }),
        json!({ "slug": "new-slug" }),
    ] {
        let (status, response) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            body.clone(),
            Some(&guest_cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "guest refused {body}");
        assert_eq!(response["error"], "unauthorized");
        assert_eq!(response["type"], "bakasync:problem:unauthorized");
    }
    let stored = read_room(&rooms, "room-1");
    assert!(!stored.room_security.join_password_enabled);
    assert_eq!(stored.display_name, None);
}

#[tokio::test]
async fn moderator_may_only_change_the_display_name() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (owner_cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (mod_cookie, mod_uid) = register(&sessions, &accounts, "Mod").await;
    let rooms = KevyStore::default();
    let mut state = owner_room(&owner_uid);
    add_participant(
        &mut state,
        &mod_uid,
        Participant::new(Role::Moderator, 1),
        1,
    );
    put_room(&rooms, &state);

    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "displayName": "Mod Lounge" }),
        Some(&mod_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["displayName"], "Mod Lounge");
    assert_eq!(
        read_room(&rooms, "room-1").display_name.as_deref(),
        Some("Mod Lounge")
    );

    for body in [
        json!({ "joinPassword": "nope" }),
        json!({ "defaultRole": "guest" }),
        json!({ "youtubeIframe": false }),
        json!({ "slug": "mod-slug" }),
    ] {
        let (status, body) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            body.clone(),
            Some(&mod_cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "moderator refused {body}");
        assert_eq!(body["error"], "unauthorized");
    }
    let _ = owner_cookie;
}

#[tokio::test]
async fn anonymous_owner_keeps_password_and_display_name_but_not_slug() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    let pair = json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"} });

    let mut body = json!({ "joinPassword": "anon-pw", "displayName": "Anon Lounge" });
    for (key, value) in pair.as_object().expect("object").iter() {
        body[key] = value.clone();
    }
    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        body,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["displayName"], "Anon Lounge");
    let stored = read_room(&rooms, "room-1");
    assert!(stored.room_security.join_password_enabled);
    assert_eq!(stored.display_name.as_deref(), Some("Anon Lounge"));

    // The slug stays signed-in-owner-only for anonymous owners.
    let mut body = json!({ "slug": "anon-slug" });
    for (key, value) in pair.as_object().expect("object").iter() {
        body[key] = value.clone();
    }
    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        body,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"], "unauthorized");
    assert!(rooms.has_key(&keys::room_state("room-1")));
    assert!(!rooms.has_key(&keys::room_state("anon-slug")));
}

#[tokio::test]
async fn bad_fields_reject_all_or_nothing() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&uid));

    // A good password plus a bad slug: `slug_invalid`, and the password
    // must not land either.
    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "joinPassword": "s3cret", "slug": "has spaces" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "slug_invalid");
    assert_eq!(body["type"], "bakasync:problem:slug_invalid");
    let stored = read_room(&rooms, "room-1");
    assert!(!stored.room_security.join_password_enabled);
    assert_eq!(stored.owner_id, uid);

    for (body, error) in [
        (json!({ "joinPassword": "" }), "invalid_payload"),
        (json!({ "defaultRole": "owner" }), "invalid_payload"),
        (json!({ "defaultRole": null }), "invalid_payload"),
        (json!({ "youtubeIframe": "yes" }), "invalid_payload"),
        (json!({ "displayName": "n".repeat(65) }), "invalid_payload"),
        (json!({ "slug": "  " }), "invalid_payload"),
    ] {
        let (status, response) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            body.clone(),
            Some(&cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "rejects {body}");
        assert_eq!(response["error"], error);
    }
}

/// SYNC-190: the anonymous owner's public id with the wrong secret must not
/// inherit the owner role. Every owner-only field 403s and nothing persists.
#[tokio::test]
async fn anonymous_owner_wrong_secret_gets_403_and_persists_nothing() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    let before = read_room(&rooms, "room-1");

    for body in [
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "joinPassword": "nope" }),
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "defaultRole": "moderator" }),
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "youtubeIframe": true }),
    ] {
        let (status, response) = patch(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            body.clone(),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "wrong secret refused {body}");
        assert_eq!(response["error"], "unauthorized");
    }
    assert_eq!(read_room(&rooms, "room-1"), before, "nothing persists");
}

/// SYNC-190: the anonymous moderator's public id with the wrong secret must
/// not keep the moderator role for the display name.
#[tokio::test]
async fn anonymous_moderator_wrong_secret_gets_403_on_display_name() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "mod-1", Participant::new(Role::Moderator, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    rooms.hset(
        &keys::room_identity("room-1"),
        "mod-1",
        &hash_secret("mod-secret").unwrap(),
    );

    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "mod-1", "userSecret": "wrong"}, "displayName": "Hijack" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"], "unauthorized");
    assert_eq!(read_room(&rooms, "room-1").display_name, None);
}

/// SYNC-190: the verified pairs still succeed on the fields each role may
/// change (and the moderator role is still enforced for owner-only fields).
#[tokio::test]
async fn anonymous_correct_pairs_still_succeed() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "mod-1", Participant::new(Role::Moderator, 1), 1);
    put_room(&rooms, &state);
    rooms.hset(
        &keys::room_identity("room-1"),
        "anon-1",
        &hash_secret("anon-secret").unwrap(),
    );
    rooms.hset(
        &keys::room_identity("room-1"),
        "mod-1",
        &hash_secret("mod-secret").unwrap(),
    );

    let (status, _) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"}, "joinPassword": "anon-pw" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        read_room(&rooms, "room-1")
            .room_security
            .join_password_enabled
    );

    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "mod-1", "userSecret": "mod-secret"}, "displayName": "Mod Lounge" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["displayName"], "Mod Lounge");

    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "identity": {"userId": "mod-1", "userSecret": "mod-secret"}, "joinPassword": "nope" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["error"], "unauthorized");
}

/// SYNC-190: `defaultRole` is not tri-state — explicit null is
/// `invalid_payload` and persists nothing.
#[tokio::test]
async fn default_role_null_is_invalid_payload() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&uid));
    let before = read_room(&rooms, "room-1").room_security.default_join_role;

    let (status, response) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "defaultRole": null }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(response["error"], "invalid_payload");
    assert_eq!(
        read_room(&rooms, "room-1").room_security.default_join_role,
        before,
        "nothing persists"
    );
}
