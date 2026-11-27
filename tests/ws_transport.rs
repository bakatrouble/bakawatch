//! WS transport integration tests: upgrade, heartbeat clock,
//! queue cap, requestId dedupe, and drain — all against an ephemeral port and
//! the live store.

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
use tokio_tungstenite::{connect_async, tungstenite::Message};

use bakawatch_api::routes::transport::health::HealthState;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::test_helpers::live_store;
use bakawatch_ws::{HeartbeatConfig, SocketConfig, WsState};

/// Ws state over a fresh live store.
async fn live_state() -> WsState {
    WsState::new(RoomHub::new(live_store().await))
}

fn fast_heartbeat() -> SocketConfig {
    SocketConfig {
        heartbeat: HeartbeatConfig {
            ping_interval: Duration::from_millis(50),
            pong_timeout: Duration::from_millis(500),
        },
        ..SocketConfig::default()
    }
}

async fn spawn(state: WsState) -> SocketAddr {
    let health = HealthState::fake(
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

async fn connect(
    addr: SocketAddr,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let url = format!("ws://{addr}/api/ws");
    connect_async(url).await.expect("upgrade").0
}

#[tokio::test]
async fn ws_upgrade_succeeds() {
    let addr = spawn(live_state().await).await;
    let mut ws = connect(addr).await;
    assert!(ws.close(None).await.is_ok());
}

#[tokio::test]
async fn pong_produces_session_clock() {
    let addr = spawn(live_state().await.with_socket_config(fast_heartbeat())).await;
    let mut ws = connect(addr).await;

    let found = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Ping(payload))) => {
                    ws.send(Message::Pong(payload)).await.unwrap();
                }
                Some(Ok(Message::Text(text))) => {
                    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                    if value["type"] == "session:clock" {
                        assert!(value["payload"]["serverNowMs"].is_u64());
                        assert!(value["payload"]["rttMs"].is_u64());
                        return;
                    }
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    })
    .await;
    assert!(found.is_ok(), "no session:clock within timeout");
}

#[tokio::test]
async fn queue_cap_closes_socket() {
    let state = live_state().await.with_fanout_capacity(4096);
    let addr = spawn(state.clone()).await;
    let mut ws = connect(addr).await;

    // Wait until the socket has subscribed: broadcast drops events published
    // with zero receivers, so flooding before subscribe would lose the flood
    // and the socket would never close (publish-before-subscribe race).
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.receiver_count() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("socket subscribed to fan-out");

    // Flood without reading: TCP buffers must fill, the 64-slot queue must
    // overflow, and the socket must die with close code 1013.
    // Every fan-out event is a typed `ServerMessage`; a `room:error` with a
    // 4 KiB reason fills the peer's buffers the same as the old test frame.
    let pad = "x".repeat(4096);
    for _ in 0..3000 {
        state.fanout().publish(FanoutEvent::broadcast(
            bakawatch_schema::ws::ServerMessage::room_error_with_reason("invalid_payload", &pad),
        ));
    }

    let closed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(Some(frame)))) => return u16::from(frame.code),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return 0,
            }
        }
    })
    .await
    .expect("socket did not close within timeout");
    assert_eq!(closed, 1013, "expected queue-full close code 1013");
}

#[tokio::test]
async fn duplicate_request_id_is_ignored() {
    let addr = spawn(live_state().await).await;
    let mut ws = connect(addr).await;

    // Flat envelope: fields inline, no `payload` object. The
    // pair-less join is rejected once; the duplicate is silently dropped.
    let envelope = r#"{"type":"room:join","requestId":"dup-1"}"#;
    ws.send(Message::Text(envelope.to_string().into()))
        .await
        .unwrap();
    ws.send(Message::Text(envelope.to_string().into()))
        .await
        .unwrap();

    // Exactly one `room:join:rejected`, then silence (pings excluded) well
    // inside the default 20 s ping interval.
    let mut rejected = 0;
    let outcome = tokio::time::timeout(Duration::from_millis(300), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Ping(payload))) => {
                    ws.send(Message::Pong(payload)).await.unwrap();
                }
                Some(Ok(Message::Text(text))) => {
                    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                    // Heartbeat clock is server-initiated, not a reply.
                    if value["type"] == "session:clock" {
                        continue;
                    }
                    assert_eq!(value["type"], "room:join:rejected");
                    assert_eq!(value["payload"]["reason"], "identity_mismatch");
                    rejected += 1;
                }
                Some(Ok(_)) => {}
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    })
    .await;
    assert!(outcome.is_err(), "expected silence after the reject");
    assert_eq!(rejected, 1, "duplicate requestId must not redispatch");
}

#[tokio::test]
async fn drain_closes_sockets_and_rejects_new_upgrades() {
    let state = live_state().await;
    let addr = spawn(state.clone()).await;
    let mut first = connect(addr).await;
    let mut second = connect(addr).await;
    assert!(state.fanout().subscribe().is_empty());

    state.drain();
    assert!(state.is_draining());

    for ws in [&mut first, &mut second] {
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(Some(frame)))) => return u16::from(frame.code),
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => return 0,
                }
            }
        })
        .await
        .expect("drained socket did not close");
        assert_eq!(closed, 1012, "expected draining close code 1012");
    }

    let url = format!("ws://{addr}/api/ws");
    assert!(connect_async(url).await.is_err(), "upgrade during drain");
}
