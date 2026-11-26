//! P2P signaling passthrough tests (L02): guest offer reaches the provider
//! only, unknown targets nack, oversized SDP nacks, the WS bucket denies
//! after its burst, and nothing is stored. Real sockets, live store.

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

use std::{net::SocketAddr, time::Duration};

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::{MaybeTlsStream, connect_async, tungstenite::Message};

use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::room::lifecycle::admission::create_room;
use bakawatch_schema::room::caller::Caller;
use bakawatch_store::Store;
use bakawatch_store::test_helpers::live_store;
use bakawatch_ws::WsState;

type WsStream = tokio_tungstenite::WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

async fn spawn(state: WsState) -> SocketAddr {
    let health = bakawatch_api::routes::HealthState::fake(
        true,
        false,
        bakawatch_media::ytdlp::YtDlpMetrics::default(),
        serde_json::Value::Null,
    );
    let app = axum::Router::new()
        .nest("/api", bakawatch_api::routes::health::router(health))
        .merge(bakawatch_ws::router(state));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

async fn connect(addr: SocketAddr) -> WsStream {
    connect_async(format!("ws://{addr}/api/ws"))
        .await
        .expect("upgrade")
        .0
}

fn join_frame(user: &str, secret: &str, room: Option<&str>) -> Message {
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

fn signal_frame(target: &str, signal: &serde_json::Value) -> Message {
    Message::Text(
        serde_json::json!({
            "type": "local-media:webrtc:signal",
            "localMediaId": "550e8400-e29b-41d4-a716-446655440000",
            "targetUserId": target,
            "signal": signal,
        })
        .to_string()
        .into(),
    )
}

/// Next text frame as JSON, answering pings. `None` on timeout.
async fn next_event(ws: &mut WsStream, timeout: Duration) -> Option<serde_json::Value> {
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

/// Next event of one type, ignoring everything else.
async fn next_of_type(
    ws: &mut WsStream,
    want: &str,
    timeout: Duration,
) -> Option<serde_json::Value> {
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let event = next_event(ws, left).await?;
        if event["type"] == want {
            return Some(event);
        }
    }
    None
}

async fn join_room(
    ws: &mut WsStream,
    user: &str,
    secret: &str,
    room: Option<&str>,
) -> (String, String) {
    ws.send(join_frame(user, secret, room)).await.unwrap();
    let snapshot = next_of_type(ws, "room:snapshot", Duration::from_secs(5)).await;
    let snapshot = snapshot.expect("snapshot");
    let caps = next_of_type(ws, "session:capabilities", Duration::from_secs(5))
        .await
        .expect("capabilities");
    let room_id = snapshot["roomId"].as_str().expect("room id").to_owned();
    let role = caps["payload"]["role"].as_str().expect("role").to_owned();
    (room_id, role)
}

/// Ws state over a fresh live store; the store is returned for reads.
async fn live_state() -> (WsState, Store) {
    let store = live_store().await;
    (WsState::new(RoomHub::new(store.clone())), store)
}

/// Create a random-slug room owned by the anonymous `owner` through the REST
/// creation path (joins never create). Returns its slug.
async fn create_owned_room(store: &Store, owner: &str) -> String {
    let caller = Caller::Anonymous {
        user_id: owner.to_owned(),
        user_secret: format!("secret-{owner}"),
    };
    create_room(store, &caller, None, &WsConfig::test_config())
        .await
        .expect("create room")
}

#[tokio::test]
async fn guest_offer_reaches_provider_only() {
    let (state, store) = live_state().await;
    let addr = spawn(state).await;
    let room = create_owned_room(&store, "alice").await;

    let mut alice = connect(addr).await;
    let (_, role) = join_room(&mut alice, "alice", "secret-alice", Some(&room)).await;
    assert_eq!(role, "owner");

    let mut bob = connect(addr).await;
    let (_, role) = join_room(&mut bob, "bob", "secret-bob", Some(&room)).await;
    assert_eq!(role, "guest", "bob joins as guest");

    let mut carol = connect(addr).await;
    join_room(&mut carol, "carol", "secret-carol", Some(&room)).await;

    // Guest bob offers to owner alice: P2P starts from a guest.
    bob.send(signal_frame(
        "alice",
        &serde_json::json!({"type": "offer", "sdp": "v=0"}),
    ))
    .await
    .unwrap();
    let event = next_of_type(
        &mut alice,
        "local-media:webrtc:signal",
        Duration::from_secs(5),
    )
    .await
    .expect("provider receives the offer");
    assert_eq!(event["fromUserId"], "bob");
    assert_eq!(
        event["localMediaId"],
        "550e8400-e29b-41d4-a716-446655440000"
    );
    assert_eq!(event["signal"]["type"], "offer");

    // The sender never sees its own signal; the other room never sees it.
    for (name, ws) in [("bob", &mut bob), ("carol", &mut carol)] {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(700);
        while tokio::time::Instant::now() < deadline {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if let Some(event) = next_event(ws, left).await {
                assert_ne!(
                    event["type"], "local-media:webrtc:signal",
                    "{name} must not receive the targeted signal: {event}"
                );
            }
        }
    }
}

#[tokio::test]
async fn unknown_target_nacks_and_oversize_sdp_nacks() {
    let (state, store) = live_state().await;
    let addr = spawn(state).await;
    let room = create_owned_room(&store, "alice").await;

    let mut alice = connect(addr).await;
    join_room(&mut alice, "alice", "secret-alice", Some(&room)).await;
    let mut bob = connect(addr).await;
    join_room(&mut bob, "bob", "secret-bob", Some(&room)).await;

    bob.send(signal_frame(
        "ghost",
        &serde_json::json!({"type": "offer", "sdp": "v=0"}),
    ))
    .await
    .unwrap();
    let nack = next_of_type(&mut bob, "room:error", Duration::from_secs(5))
        .await
        .expect("target_not_in_room nack");
    assert_eq!(nack["payload"]["code"], "target_not_in_room");

    bob.send(signal_frame(
        "alice",
        &serde_json::json!({"type": "offer", "sdp": "x".repeat(257 * 1024)}),
    ))
    .await
    .unwrap();
    let nack = next_of_type(&mut bob, "room:error", Duration::from_secs(5))
        .await
        .expect("invalid_payload nack");
    assert_eq!(nack["payload"]["code"], "invalid_payload");
}

#[tokio::test]
async fn rate_limit_denies_after_the_burst_and_nothing_is_stored() {
    let (state, store) = live_state().await;
    let addr = spawn(state).await;

    let room = create_owned_room(&store, "erin").await;
    let mut erin = connect(addr).await;
    join_room(&mut erin, "erin", "secret-erin", Some(&room)).await;
    let mut dave = connect(addr).await;
    join_room(&mut dave, "dave", "secret-dave", Some(&room)).await;

    let revision_before = store
        .live
        .get_state(&room)
        .await
        .expect("room record reads")
        .expect("room exists")
        .structural_revision;

    // 60 cells / 4 per message = 15 accepted; the 16th is rate-limited.
    for _ in 0..16 {
        dave.send(signal_frame("erin", &serde_json::json!({"type": "ice"})))
            .await
            .unwrap();
    }
    let mut denied = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if let Some(event) = next_event(&mut dave, left).await
            && event["type"] == "room:error"
            && event["payload"]["code"] == "rate_limited"
        {
            denied = Some(event);
            break;
        }
    }
    let denied = denied.expect("bucket denies after the burst");
    assert!(denied["payload"]["retryAfterMs"].is_number());

    // Erin drains her 15 forwarded signals so her queue never fills.
    let mut forwarded = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while forwarded < 15 && tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if let Some(event) = next_event(&mut erin, left).await
            && event["type"] == "local-media:webrtc:signal"
        {
            forwarded += 1;
        }
    }
    assert_eq!(forwarded, 15, "burst forwarded, excess dropped");

    // The live record's revision is the stored-state check; the fake's room
    // count has no live equivalent, so "no room created" is not asserted.
    let live = store
        .live
        .get_state(&room)
        .await
        .expect("room record reads")
        .expect("room kept");
    assert_eq!(
        live.structural_revision, revision_before,
        "signals store nothing"
    );
}
