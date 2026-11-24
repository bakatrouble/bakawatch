//! Shared harness: boot the production-like router on `127.0.0.1:0` and
//! drive it over HTTP (`reqwest`) plus real WebSocket (`tokio-tungstenite`).
//!
//! The composition follows `bakawatch_api::app::build_api_router` (the same
//! builder `run_serve` uses): a fresh live store per server (own Valkey
//! keyspace plus in-memory SQL). Media check stays unmounted (no yt-dlp
//! handle in tests).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use clap::Parser as _;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::{ClientRequestBuilder, Message};
use tokio_tungstenite::{MaybeTlsStream, connect_async};

use bakawatch::cli::Cli;
use bakawatch_api::app::{build_api_router, surface};
use bakawatch_api::session::{SESSION_COOKIE_NAME, session_layer};
use bakawatch_auth::session::accounts::SessionAccounts;
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;
use bakawatch_ws::WsState;
use std::sync::Arc;

/// Real socket stream type for the scenario files.
pub type WsStream = tokio_tungstenite::WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// Password used for every e2e account (above the default 12-char minimum).
pub const E2E_PASSWORD: &str = "live-e2e-password-1";

/// Live server under test: HTTP base URL plus the store.
pub struct E2e {
    /// Base HTTP URL, e.g. `http://127.0.0.1:41233`.
    pub http_base: String,
    /// Bound socket address (the WS URL is derived from this).
    pub addr: SocketAddr,
    /// Plain HTTP client; cookies are handled manually below.
    pub client: reqwest::Client,
    /// Fresh live store backing this server (own keyspace + SQL db).
    pub store: Store,
}

/// Monotonic suffix so parallel tests never share rooms or users.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique tag over `[a-z0-9-]` (valid inside slugs and usernames).
pub fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!(
        "{}-{:06x}-{}",
        std::process::id() % 1000,
        nanos % 0x00ff_ffff,
        n % 1000
    )
}

/// Boot the production-like router with the given `ALLOW_ANONYMOUS` value.
///
/// # Panics
///
/// When `VALKEY_TEST_URL` is unset or Valkey is unreachable.
pub async fn spawn(allow_anonymous: bool) -> E2e {
    let url = bakawatch_store::test_helpers::valkey_test_url();
    // Fresh store for this server, so parallel scenarios never share keys.
    let store = bakawatch_store::test_helpers::live_store().await;
    let flag = format!("--allow-anonymous={allow_anonymous}");
    let serve = Cli::try_parse_from(["bakawatch", "--valkey-url", url.as_str(), flag.as_str()])
        .expect("test config args")
        .serve
        .settings()
        .expect("test serve settings");
    // Same composition as production (`run_serve`): the hub owns the store,
    // the WS route is mounted here, and the API surface wraps both.
    let ws_config = bakawatch_api::ws_config::ws_config(
        &serve.auth,
        &serve.realtime,
        &serve.media,
        &serve.store,
    );
    let hub = RoomHub::new(store.clone()).with_serve_config(ws_config.clone());
    let api_config = bakawatch_api::config::ApiConfig {
        api: serve.api.clone(),
        auth: serve.auth.clone(),
        media: serve.media.clone(),
    };
    let api = build_api_router(
        &api_config,
        &ws_config,
        &store,
        None,
        &hub,
        &RateLimitMetrics::new(),
        bakawatch::openapi::router(),
    )
    .expect("test router builds");
    let ws_state =
        WsState::new(hub).with_account_resolver(Arc::new(SessionAccounts::new(store.clone())));
    let ws = bakawatch_ws::router(ws_state)
        .layer(session_layer(&store, serve.api.public_domain.as_deref()));
    let app = surface(&serve.api, api.merge(ws));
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
    }
}

/// First `bakawatch_session=<value>` segment of the `set-cookie` headers.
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

/// Remove a room's live keys (state, identity, presence). Best-effort.
/// Each server owns its keyspace, so this only tidies within the test.
pub async fn cleanup_room(store: &Store, room: &str) {
    use bakawatch_store::valkey::keys;
    let _ = store
        .live
        .delete_keys(&[
            keys::room_state(room),
            keys::room_identity(room),
            keys::room_presence(room),
        ])
        .await;
}

/// No-op: accounts live in the per-server SQL database and sessions expire
/// on their own; the unique usernames make leftovers harmless.
pub fn cleanup_user(_store: &Store, _uid: &str, _username_lower: &str) {}
