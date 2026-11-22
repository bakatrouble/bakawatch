//! Shared plumbing for the `playlist_rest` scenarios: router mounting,
//! account registration, room seeding, calls, and fan-out snapshots.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use clap::Parser as _;
use serde_json::Value;
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync_api::routes::playlist::{PlaylistState, router};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_config::Cli;
use bakasync_domain::accounts::{RegisterOutcome, register_account};
use bakasync_domain::state::{OwnerKind, PlaylistItem, create_room_state};
use bakasync_realtime::identity::hash_secret;
use bakasync_store::sql::SqlStore;
use bakasync_store::valkey::keys;
use bakasync_ws::WsState;

pub(crate) fn serve_config() -> bakasync_config::ServeConfig {
    Cli::try_parse_from(["bakasync", "--valkey-url", "redis://127.0.0.1:6379"])
        .expect("serve config parses")
        .serve
}

pub(crate) fn app(
    rooms: bakasync_store::valkey::Store,
    accounts: SqlStore,
    sessions: &MemoryStore,
    ws: WsState,
) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(PlaylistState::new(rooms, accounts, serve_config()).with_ws(ws)),
        )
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
        uid,
        format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id")),
    )
}

pub(crate) async fn put_room(
    kv: &bakasync_store::test_helpers::Kv,
    state: &bakasync_domain::state::RoomState,
) {
    kv.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    )
    .await;
    kv.sadd(keys::room_index(), &state.room_id).await;
}

pub(crate) async fn store_identity(
    kv: &bakasync_store::test_helpers::Kv,
    room: &str,
    user: &str,
    secret: &str,
) {
    kv.hset(
        &keys::room_identity(room),
        user,
        &hash_secret(secret).unwrap(),
    )
    .await;
}

pub(crate) fn item(id: &str, name: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        name: name.to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: format!("https://example.com/{id}.mp4"),
        playable_url: format!("https://example.com/{id}.mp4"),
        ingest_status: "ready".to_owned(),
        ..Default::default()
    }
}

pub(crate) fn room_with_items(
    room: &str,
    owner: &str,
    items: Vec<PlaylistItem>,
) -> bakasync_domain::state::RoomState {
    let mut state = create_room_state(room, owner, OwnerKind::User, 1);
    state.playlist = items;
    state
}

pub(crate) async fn call(
    app: axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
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

pub(crate) fn snapshot_of(
    rx: &mut tokio::sync::broadcast::Receiver<bakasync_wire::fanout::FanoutEvent>,
) -> Value {
    let event = rx.try_recv().expect("snapshot fanned out");
    assert_eq!(event.room_id.as_deref(), Some("room-1"));
    assert_eq!(event.value["type"], "room:snapshot");
    event.value
}
