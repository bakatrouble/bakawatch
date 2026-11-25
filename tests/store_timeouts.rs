//! Per-operation Valkey timeouts.
//!
//! A server that accepts but never answers must surface
//! `StoreError::Timeout` within the bound (not stall the caller); a fast
//! future must succeed under the bound; and a live Valkey round trip must
//! succeed through [`Store`] with a short bound. The live round trip needs VALKEY_TEST_URL
//! when the binary is absent, so plain `cargo test` stays green.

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

use std::time::Duration;

use bakawatch_store::valkey::{StoreError, with_timeout};

/// The bound fires against a connection that never answers: the TCP
/// handshake completes, but no RESP byte ever arrives, so the outer bound is
/// the only thing that returns. No Valkey client types are used here; the
/// timeout helper is transport-agnostic.
#[tokio::test]
async fn op_timeout_fires_against_silent_server() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let port = listener.local_addr().expect("bound port").port();
    // Hold accepted sockets open and never reply: the handshake and every
    // command stall, so the outer bound is the only thing that returns.
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
        }
    });
    let addr = format!("127.0.0.1:{port}");
    let start = std::time::Instant::now();
    let err = with_timeout("ping", None, Duration::from_millis(100), async {
        let _stream = tokio::net::TcpStream::connect(&addr)
            .await
            .map_err(|_| StoreError::client_msg("connect"))?;
        let _: () = std::future::pending().await;
        Ok::<(), StoreError>(())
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
        Ok::<i64, StoreError>(7)
    })
    .await
    .expect("fast op");
    assert_eq!(value, 7);
}

/// A live round trip succeeds through [`Store`] with a 2 s bound.
#[tokio::test]
async fn store_roundtrip_under_short_timeout() {
    let url = bakawatch_store::test_helpers::valkey_test_url();
    let store = bakawatch_store::test_helpers::connect_store_with_timeout(
        &url,
        Duration::from_millis(2000),
    )
    .await
    .expect("connect to Valkey")
    .with_key_prefix("t-timeout:");
    let probe_key = format!("t-timeout-{}", std::process::id());
    store.set(&probe_key, "v").await.expect("set under bound");
    assert_eq!(
        store.get(&probe_key).await.expect("get under bound"),
        Some("v".to_owned())
    );
    store.del(&probe_key).await.expect("del under bound");
}
