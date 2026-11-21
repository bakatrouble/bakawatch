//! Live-Valkey integration test for the store layer.
//!
//! Ignored by default: it needs a real Valkey. Run it with, e.g.:
//! `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test --test store_valkey -- --ignored`

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakasync::storage::valkey::{Store, keys};

/// Exercises connect, ping, plain set/get/del, TTL set, and TTL refresh
/// against a live Valkey.
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_roundtrip() {
    let url = std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set to run this test (e.g. redis://127.0.0.1:6399)");
    let store = Store::connect(&url).await.expect("connect to Valkey");
    assert!(store.is_healthy().await, "PING must succeed");
    store.ping().await.expect("ping must succeed");

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let room = format!("t03-test-{stamp}");
    let state_key = keys::room_state(&room);

    // Persistent key: no TTL.
    store
        .set(&state_key, r#"{"owner":"t03"}"#)
        .await
        .expect("set room state");
    assert_eq!(
        store.get(&state_key).await.expect("get room state"),
        Some(r#"{"owner":"t03"}"#.to_owned())
    );
    assert_eq!(
        store.ttl(&state_key).await.expect("ttl of persistent key"),
        None,
        "rooms have no TTL"
    );

    // TTL key: viewer capability honored within its window.
    let viewer_key = keys::viewer_capability(&room, "u1");
    store
        .set_with_ttl(&viewer_key, "tok", 60)
        .await
        .expect("set viewer capability");
    let ttl = store
        .ttl(&viewer_key)
        .await
        .expect("ttl of viewer key")
        .expect("viewer key must have a TTL");
    assert!((1..=60).contains(&ttl), "unexpected viewer TTL: {ttl}");
    assert!(
        store
            .touch(&viewer_key, 60)
            .await
            .expect("touch viewer key")
    );

    // Invalid scheme is rejected without touching the network.
    assert!(
        Store::connect("http://127.0.0.1:6399").await.is_err(),
        "non-redis scheme must be rejected"
    );

    store.del(&state_key).await.expect("del room state");
    store.del(&viewer_key).await.expect("del viewer key");
    assert_eq!(store.get(&state_key).await.expect("get after del"), None);
}
