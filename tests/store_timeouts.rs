//! Per-operation Valkey timeouts (SYNC-114).
//!
//! A server that accepts but never answers must surface
//! `StoreError::Timeout` within the bound (not stall the caller); a fast
//! future must succeed under the bound; and a live kevy round trip must
//! succeed through [`Store`] with a short bound. Kevy tests skip (pass)
//! when the binary is absent, so plain `cargo test` stays green.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

mod support;

use std::time::Duration;

use bakasync::storage::valkey::{Store, StoreError, with_timeout};

/// The bound fires against a connection that never answers (blackhole
/// listener: TCP connects, but no RESP byte ever arrives).
#[tokio::test]
async fn op_timeout_fires_against_silent_server() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let port = listener.local_addr().expect("bound port").port();
    // Hold accepted sockets open and never reply: the RESP handshake and
    // every command stall, so the outer bound is the only thing that returns.
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
        }
    });
    let client = redis::Client::open(format!("redis://127.0.0.1:{port}/")).expect("client opens");
    let start = std::time::Instant::now();
    let err = with_timeout("ping", None, Duration::from_millis(100), async {
        let mut conn = client.get_multiplexed_async_connection().await?;
        let pong: String = redis::cmd("PING").query_async(&mut conn).await?;
        Ok(pong)
    })
    .await
    .expect_err("silent server must time out");
    assert!(
        matches!(
            err,
            StoreError::Timeout {
                op: "ping",
                timeout_ms: 100
            }
        ),
        "{err:?}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "bound must fire promptly"
    );
}

/// A normal operation under the timeout still succeeds.
#[tokio::test]
async fn op_under_timeout_succeeds() {
    let value: i64 = with_timeout("eval", None, Duration::from_secs(5), async {
        Ok::<i64, redis::RedisError>(7)
    })
    .await
    .expect("fast op");
    assert_eq!(value, 7);
}

/// A live round trip succeeds through [`Store`] with a 2 s bound.
#[tokio::test]
async fn store_roundtrip_under_short_timeout_against_kevy() {
    let Some(kevy) = support::KevyServer::try_start() else {
        return;
    };
    let store = Store::connect_with_timeout(&kevy.url(), Duration::from_millis(2000))
        .await
        .expect("connect to kevy");
    let key = format!("t-timeout-{}", std::process::id());
    store.set(&key, "v").await.expect("set under bound");
    assert_eq!(
        store.get(&key).await.expect("get under bound"),
        Some("v".to_owned())
    );
    store.del(&key).await.expect("del under bound");
}
