//! WS join wiring tests (follow-up): join → snapshot over a real
//! socket, `presence:batch` reaching only the room's sockets, and the
//! `room:deleted` close. All against the live store (`VALKEY_TEST_URL`).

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
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::Store;
use bakawatch_store::test_helpers::live_store;
use bakawatch_ws::WsState;

/// Ws state over a fresh live store (its own Valkey keyspace and SQL db),
/// with the store handle the test creates rooms in.
async fn live_state() -> (Store, WsState) {
    let store = live_store().await;
    (store.clone(), WsState::new(RoomHub::new(store)))
}

/// Create a random-slug room owned by the anonymous `owner` (secret
/// `secret-<owner>`) through the REST creation path, in the server's store.
/// Joins over the socket never create rooms, so every test does this first.
async fn create_owned_room(store: &Store, owner: &str) -> String {
    let caller = Caller::Anonymous {
        user_id: owner.to_owned(),
        user_secret: format!("secret-{owner}"),
    };
    create_room(store, &caller, None, &WsConfig::test_config())
        .await
        .expect("create room")
}

type WsStream = tokio_tungstenite::WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

async fn spawn(state: WsState) -> SocketAddr {
    let health = bakawatch_api::routes::transport::health::HealthState::fake(
        true,
        false,
        bakawatch_schema::http::system::YtDlpMetrics::default(),
        None,
    );
    let app = axum::Router::new()
        .nest(
            "/api",
            bakawatch_api::routes::transport::health::router(health),
        )
        .merge(bakawatch_ws::router(state));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

async fn connect(addr: SocketAddr) -> WsStream {
    let url = format!("ws://{addr}/api/ws");
    connect_async(url).await.expect("upgrade").0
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

/// Collect text events until `want` types arrived or the timeout elapses.
async fn collect_until(
    ws: &mut WsStream,
    want: &[&str],
    timeout: Duration,
) -> Vec<serde_json::Value> {
    let mut got = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let deadline = tokio::time::Instant::now() + timeout;
    while seen.len() < want.len() {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            break;
        }
        let Some(event) = next_event(ws, left).await else {
            break;
        };
        if let Some(kind) = event["type"].as_str()
            && want.contains(&kind)
        {
            seen.insert(kind.to_owned());
        }
        got.push(event);
    }
    got
}

#[tokio::test]
async fn join_then_snapshot_over_real_socket() {
    let (store, state) = live_state().await;
    let addr = spawn(state).await;
    let mut ws = connect(addr).await;
    let room = create_owned_room(&store, "alice").await;

    ws.send(join_frame("alice", "secret-alice", Some(&room)))
        .await
        .unwrap();
    let events = collect_until(
        &mut ws,
        &["room:snapshot", "session:capabilities", "room:control"],
        Duration::from_secs(5),
    )
    .await;

    for kind in ["room:snapshot", "session:capabilities", "room:control"] {
        assert!(
            events.iter().any(|e| e["type"] == kind),
            "missing {kind} in {events:?}"
        );
    }
    let snapshot = events
        .iter()
        .find(|e| e["type"] == "room:snapshot")
        .expect("snapshot");
    assert_eq!(snapshot["roomId"], room.as_str());
    // The creator owns the room and may mutate.
    assert_eq!(snapshot["payload"]["owners"][0], "alice");
    let caps = events
        .iter()
        .find(|e| e["type"] == "session:capabilities")
        .expect("capabilities");
    assert_eq!(caps["payload"]["role"], "owner");
    assert_eq!(caps["payload"]["canMutate"], true);
    // The live store mints the range-route capability on join.
    assert!(
        caps["payload"]["viewerToken"]
            .as_str()
            .is_some_and(|token| !token.is_empty())
    );
}

#[tokio::test]
async fn presence_batch_reaches_room_only() {
    let (store, state) = live_state().await;
    let addr = spawn(state).await;

    // Room A (alice) and room C (carol) exist; alice joins A, carol joins C.
    let room_a = create_owned_room(&store, "alice").await;
    let room_c = create_owned_room(&store, "carol").await;
    assert_ne!(room_a, room_c, "random slugs differ");
    let mut alice = connect(addr).await;
    alice
        .send(join_frame("alice", "secret-alice", Some(&room_a)))
        .await
        .unwrap();
    let events = collect_until(&mut alice, &["room:snapshot"], Duration::from_secs(5)).await;
    assert!(events.iter().any(|e| e["type"] == "room:snapshot"));

    let mut carol = connect(addr).await;
    carol
        .send(join_frame("carol", "secret-carol", Some(&room_c)))
        .await
        .unwrap();
    let events = collect_until(&mut carol, &["room:snapshot"], Duration::from_secs(5)).await;
    assert!(events.iter().any(|e| e["type"] == "room:snapshot"));

    // Socket B joins A's room.
    let mut bob = connect(addr).await;
    bob.send(join_frame("bob", "secret-bob", Some(&room_a)))
        .await
        .unwrap();
    let events = collect_until(&mut bob, &["room:snapshot"], Duration::from_secs(5)).await;
    assert!(events.iter().any(|e| e["type"] == "room:snapshot"));

    // A and B each see a presence batch for room A naming both members.
    for (name, ws) in [("alice", &mut alice), ("bob", &mut bob)] {
        let batch = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let event = next_event(ws, Duration::from_secs(5)).await.expect("frame");
                if event["type"] == "presence:batch" && event["roomId"] == room_a.as_str() {
                    let members: Vec<&str> = event["payload"]["entries"]
                        .as_array()
                        .expect("entries array")
                        .iter()
                        .filter_map(|e| e["userId"].as_str())
                        .collect();
                    if members.contains(&"alice") && members.contains(&"bob") {
                        return event;
                    }
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{name} saw no full presence:batch for room A"));
        assert_eq!(batch["payload"]["roomId"], room_a.as_str());
    }

    // Carol's room is quiet of room A: nothing she receives names room A.
    let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
    while tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if let Some(event) = next_event(&mut carol, left).await {
            for key in [
                event["roomId"].as_str(),
                event["payload"]["roomId"].as_str(),
            ] {
                assert_ne!(
                    key,
                    Some(room_a.as_str()),
                    "room C socket received room A traffic: {event}"
                );
            }
        }
    }
}

#[tokio::test]
async fn room_deleted_sends_message_and_closes() {
    let (store, state) = live_state().await;
    let addr = spawn(state.clone()).await;
    let room = create_owned_room(&store, "dave").await;

    let mut ws = connect(addr).await;
    ws.send(join_frame("dave", "secret-dave", Some(&room)))
        .await
        .unwrap();
    let events = collect_until(&mut ws, &["room:snapshot"], Duration::from_secs(5)).await;
    assert!(events.iter().any(|e| e["type"] == "room:snapshot"));

    // room deletion owns the deletion; here the event is published directly and the
    // transport must deliver it, then close the member socket.
    state.fanout().publish(FanoutEvent::room(
        &room,
        bakawatch_realtime::dispatch::s2c::room_deleted_event(&room),
    ));

    let mut saw_deleted = false;
    let code = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                    if value["type"] == "room:deleted" {
                        saw_deleted = true;
                    }
                }
                Some(Ok(Message::Close(Some(frame)))) => return u16::from(frame.code),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return 0,
            }
        }
    })
    .await
    .expect("socket did not close after room:deleted");
    assert!(saw_deleted, "room:deleted must be delivered before close");
    assert_eq!(code, 1000);
}

/// Live-store join over a real socket. Each `live_store()` call is its own
/// keyspace, so nothing needs cleanup afterwards.
#[tokio::test]
async fn live_valkey_join_then_snapshot() {
    use clap::Parser as _;

    let store = live_store().await;
    let room = create_owned_room(&store, "live-ws").await;
    let url = bakawatch_store::test_helpers::valkey_test_url();
    let serve = bakawatch::cli::Cli::try_parse_from(["bakawatch", "--valkey-url", url.as_str()])
        .expect("test config args")
        .serve
        .settings()
        .expect("test serve settings");
    let state =
        WsState::new(RoomHub::new(store)).with_serve_config(bakawatch_api::ws_config::ws_config(
            &serve.auth,
            &serve.realtime,
            &serve.media,
            &serve.store,
        ));
    let addr = spawn(state).await;

    let mut ws = connect(addr).await;
    ws.send(join_frame("live-ws", "secret-live-ws", Some(&room)))
        .await
        .unwrap();
    let events = collect_until(&mut ws, &["room:snapshot"], Duration::from_secs(10)).await;
    assert!(
        events.iter().any(|e| e["type"] == "room:snapshot"),
        "live snapshot"
    );
}
