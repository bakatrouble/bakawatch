//! Shared harness: boot the production-like router on `127.0.0.1:0` and
//! drive it over HTTP (`reqwest`) plus real WebSocket (`tokio-tungstenite`).
//!
//! The composition mirrors `main.rs::run_serve`: SQL metadata (fresh temp
//! database per server) plus the live Valkey room backend, the local-auth
//! routes, and the room-deletion route, all behind the real Valkey session
//! layer. Media proxy/check routes are out of scope for these scenarios
//! and stay unmounted.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use clap::Parser as _;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::{ClientRequestBuilder, Message};
use tokio_tungstenite::{MaybeTlsStream, connect_async};

use bakasync::api::rest::auth::{AuthState, router as auth_router};
use bakasync::api::rest::rooms::{RoomsState, router as rooms_router};
use bakasync::api::ws::{RoomBackend, WsState};
use bakasync::auth::sessions::{SESSION_COOKIE_NAME, session_layer};
use bakasync::config::Cli;
use bakasync::storage::valkey::{Store, keys};

/// Real socket stream type for the scenario files.
pub type WsStream = tokio_tungstenite::WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// Password used for every e2e account (above the default 12-char minimum).
pub const E2E_PASSWORD: &str = "live-e2e-password-1";

/// Live server under test: HTTP base URL plus the Valkey store.
pub struct E2e {
    /// Base HTTP URL, e.g. `http://127.0.0.1:41233`.
    pub http_base: String,
    /// Bound socket address (the WS URL is derived from this).
    pub addr: SocketAddr,
    /// Plain HTTP client; cookies are handled manually below.
    pub client: reqwest::Client,
    /// Live Valkey store (slug claims, cleanup).
    pub store: Store,
    /// Temp SQL metadata database (accounts, room registry); dropped with
    /// the test. Kept here so the file outlives the requests.
    #[allow(dead_code)]
    db_dir: tempfile::TempDir,
}

/// Monotonic suffix so parallel tests never share rooms or users.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique tag over `[a-z0-9-]` (valid inside slugs and usernames).
pub fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!(
        "{}-{:06x}-{}",
        std::process::id() % 1000,
        nanos % 0xffffff,
        n % 1000
    )
}

/// Boot the production-like router with the given `ALLOW_ANONYMOUS` value.
///
/// # Panics
///
/// When `VALKEY_TEST_URL` is unset or Valkey is unreachable.
pub async fn spawn(allow_anonymous: bool) -> E2e {
    let url = std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
    let store = Store::connect(&url).await.expect("connect to Valkey");
    // Metadata lives in SQL like production (fresh temp database per
    // server); room state, sessions, and throttles stay on live Valkey.
    let db_dir = tempfile::tempdir().expect("temp database dir");
    let db_url = format!(
        "sqlite://{}?mode=rwc",
        db_dir.path().join("e2e.db").display()
    );
    let meta = bakasync::storage::sql::SqlStore::connect(&db_url, store.clone())
        .await
        .expect("connect to SQL metadata");
    let flag = format!("--allow-anonymous={allow_anonymous}");
    let serve = Cli::try_parse_from(["bakasync", "--valkey-url", url.as_str(), flag.as_str()])
        .expect("test config args")
        .serve;
    let ws_state = WsState::new()
        .with_serve_config(bakasync::api::ws::ws_config_from_serve(&serve))
        .with_backend(RoomBackend::live(store.clone()));
    // Same as production (`run_serve`): the registry/deletion metadata
    // comes from SQL; without this, sockets resolve callers against the
    // (empty) Valkey fallback.
    ws_state.set_meta(meta.clone());
    let app = bakasync::api::ws::router(ws_state.clone())
        .merge(auth_router(AuthState::new(meta.clone(), (&serve).into())))
        .merge(rooms_router(
            RoomsState::new(store.clone(), meta.clone()).with_ws(ws_state),
        ))
        .layer(session_layer(&store, None));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    E2e {
        http_base: format!("http://{addr}"),
        addr,
        client: reqwest::Client::new(),
        store,
        db_dir,
    }
}

/// First `bakasync_session=<value>` segment of the `set-cookie` headers.
fn session_cookie(headers: &reqwest::header::HeaderMap) -> String {
    headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|s| s.split(';').next())
        .find(|pair| pair.starts_with(&format!("{SESSION_COOKIE_NAME}=")))
        .expect("session cookie must be set")
        .to_owned()
}

/// Register `username` over HTTP; returns (uid, `Cookie` header value).
pub async fn register(e2e: &E2e, username: &str) -> (String, String) {
    let body = serde_json::json!({ "username": username, "password": E2E_PASSWORD }).to_string();
    let response = e2e
        .client
        .post(format!("{}/api/auth/register", e2e.http_base))
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .expect("register request");
    assert_eq!(response.status(), 201, "register {username}");
    let cookie = session_cookie(response.headers());
    let text = response.text().await.expect("register body");
    let json: serde_json::Value = serde_json::from_str(&text).expect("register JSON");
    let uid = json["uid"].as_str().expect("register uid").to_owned();
    (uid, cookie)
}

/// Connect a WS socket, with the session cookie when logged in.
pub async fn ws_connect(e2e: &E2e, cookie: Option<&str>) -> WsStream {
    let url = format!("ws://{}/api/ws", e2e.addr);
    if let Some(cookie) = cookie {
        let uri: Uri = url.parse().expect("ws uri");
        let builder = ClientRequestBuilder::new(uri).with_header("Cookie", cookie.to_owned());
        connect_async(builder).await.expect("ws upgrade").0
    } else {
        connect_async(url).await.expect("ws upgrade").0
    }
}

/// Anonymous `room:join` frame (browser-kept `userId + userSecret` pair).
pub fn anon_join(room: Option<&str>, user: &str, secret: &str) -> Message {
    let mut frame = serde_json::json!({
        "type": "room:join",
        "userId": user,
        "userSecret": secret,
        "sessionKind": "room",
    });
    if let Some(room) = room {
        frame["roomId"] = serde_json::json!(room);
    }
    Message::Text(frame.to_string().into())
}

/// Logged-in `room:join` frame (identity comes from the session cookie).
pub fn authed_join(room: Option<&str>) -> Message {
    let mut frame = serde_json::json!({ "type": "room:join", "sessionKind": "room" });
    if let Some(room) = room {
        frame["roomId"] = serde_json::json!(room);
    }
    Message::Text(frame.to_string().into())
}

/// Next text frame as JSON, answering pings. `None` on timeout or close.
pub async fn next_event(ws: &mut WsStream, timeout: Duration) -> Option<serde_json::Value> {
    tokio::time::timeout(timeout, async {
        loop {
            match ws.next().await? {
                Ok(Message::Ping(payload)) => {
                    ws.send(Message::Pong(payload)).await.ok()?;
                }
                Ok(Message::Text(text)) => {
                    return Some(serde_json::from_str(&text).expect("S2C JSON"));
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
}

/// Next event of one `type`, skipping everything else. `None` on timeout.
pub async fn next_of_type(
    ws: &mut WsStream,
    want: &str,
    timeout: Duration,
) -> Option<serde_json::Value> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return None;
        }
        let event = next_event(ws, left).await?;
        if event["type"].as_str() == Some(want) {
            return Some(event);
        }
    }
}

/// Largest `room:control` generation observed within `timeout` (drains the
/// socket so a later control can be compared against it).
pub async fn drain_control_generation(ws: &mut WsStream, timeout: Duration) -> i64 {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut max = 0;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            break;
        }
        match next_event(ws, left).await {
            Some(event) if event["type"].as_str() == Some("room:control") => {
                let generation = event["payload"]["generation"].as_i64().unwrap_or(0);
                max = max.max(generation);
            }
            Some(_) => {}
            None => break,
        }
    }
    max
}

/// Remove a room's Valkey keys (state, identity, presence). Best-effort.
pub async fn cleanup_room(store: &Store, room: &str) {
    for key in [
        keys::room_state(room),
        keys::room_identity(room),
        keys::room_presence(room),
    ] {
        let _ = store.del(&key).await;
    }
}

/// Remove an account's Valkey keys (best-effort: accounts live in the
/// temp SQL database, which is dropped with the server; these keys only
/// exist for rows created before the SQL migration). Sessions expire on
/// their own; the unique usernames make leftovers harmless.
pub async fn cleanup_user(store: &Store, uid: &str, username_lower: &str) {
    for key in [
        keys::user(uid),
        keys::user_name(username_lower),
        keys::user_identities(uid),
    ] {
        let _ = store.del(&key).await;
    }
}
