//! A `release` failure is warned on and never fails the extract: the winner
//! path still returns the work result (the TTL would reclaim the lock).
//!
//! The failure is produced on the live store, not by a fake: the release
//! script `GET`s the lock key, so once the lock key holds a set (changed
//! from inside the work step), the release fails with `WRONGTYPE`.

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

use bakawatch_media::ytdlp::lock::with_extract_lock_impl;
use bakawatch_store::test_helpers::{live_sql, live_valkey};
use bakawatch_store::valkey::StoreError;

#[tokio::test]
async fn release_failure_still_returns_work() {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    let store = bakawatch_store::Store::from_parts(valkey.store.clone(), sql);
    let lock_key = "media:ytdlp:lock:abc";
    let kv = valkey.kv.clone();
    let got = with_extract_lock_impl(
        &store,
        "abc",
        30,
        Duration::from_secs(5),
        Duration::from_millis(10),
        || async { Ok::<_, StoreError>(None::<String>) },
        || {
            // Turn the held lock key into a set: the release script's GET
            // now fails with WRONGTYPE, which the lock must only warn on.
            let kv = kv.clone();
            async move {
                kv.del(lock_key).await;
                kv.sadd(lock_key, "not-a-token").await;
                Ok::<_, StoreError>("work".to_owned())
            }
        },
    )
    .await
    .expect("work result survives a failed release");
    assert_eq!(got, "work");
    assert!(
        valkey.kv.has_key(lock_key).await,
        "the failed release leaves the lock key in place for the TTL"
    );
}
