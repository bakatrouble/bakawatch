//! Shared plumbing for the `playlist_rest` scenarios: router mounting,
//! account registration, room seeding, calls, and fan-out snapshots.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use clap::Parser as _;
use serde_json::Value;
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakawatch::cli::Cli;
use bakawatch_api::routes::rooms::playlist::{PlaylistState, router};
use bakawatch_api::session::SESSION_COOKIE_NAME;
use bakawatch_auth::session::{login_session, test_session};
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::identity::hash_secret;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem};
use bakawatch_store::Store;
use bakawatch_store::repos::accounts::RegisterOutcome;

pub(crate) fn ws_config() -> bakawatch_realtime::config::WsConfig {
    let serve = Cli::try_parse_from(["bakawatch", "--valkey-url", "redis://127.0.0.1:6379"])
        .expect("serve config parses")
        .serve
        .settings()
        .expect("serve settings");
    bakawatch_api::ws_config::ws_config(&serve.auth, &serve.realtime, &serve.media, &serve.store)
}

pub(crate) fn app(store: Store, sessions: &MemoryStore, hub: RoomHub) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(PlaylistState::new(store, ws_config()).with_hub(hub)),
        )
        .layer(layer)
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
        uid,
        format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id")),
    )
}

pub(crate) async fn put_room(store: &Store, state: &bakawatch_schema::room::RoomState) {
    store
        .live
        .put_state(state)
        .await
        .expect("room state stores");
}

pub(crate) async fn store_identity(store: &Store, room: &str, user: &str, secret: &str) {
    store
        .live
        .set_identity_hash(room, user, &hash_secret(secret).unwrap())
        .await
        .expect("identity hash stores");
}

pub(crate) fn item(id: &str, name: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        name: name.to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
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
) -> bakawatch_schema::room::RoomState {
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
    rx: &mut tokio::sync::broadcast::Receiver<bakawatch_schema::shared::FanoutEvent>,
) -> bakawatch_schema::shared::RoomSnapshotPayload {
    let event = rx.try_recv().expect("snapshot fanned out");
    assert_eq!(event.room_id.as_deref(), Some("room-1"));
    let bakawatch_schema::ws::ServerMessage::RoomSnapshot(snapshot) = event.value else {
        panic!("expected room:snapshot");
    };
    snapshot.payload
}
