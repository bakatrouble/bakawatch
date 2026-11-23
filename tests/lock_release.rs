//! A `release` failure is warned on and never fails the extract: the winner
//! path still returns the work result (the TTL would reclaim the lock).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::time::Duration;

use bakawatch_media::ytdlp::lock::{LockBackend, with_extract_lock_impl};
use bakawatch_store::test_helpers::live_valkey;
use bakawatch_store::valkey::Store;

/// A backend whose `release` always fails.
#[derive(Clone)]
struct ReleaseFails(Store);

#[allow(clippy::unused_async_trait_impl)] // failing fake of an async store trait; nothing to await.
impl LockBackend for ReleaseFails {
    type Error = String;

    async fn try_acquire(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        self.0
            .try_acquire(key, token, ttl_secs)
            .await
            .map_err(|err| err.to_string())
    }

    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        self.0
            .renew(key, token, ttl_secs)
            .await
            .map_err(|err| err.to_string())
    }

    async fn release(&self, _key: &str, _token: &str) -> Result<(), String> {
        Err("release boom".to_owned())
    }
}

#[tokio::test]
async fn release_failure_still_returns_work() {
    let valkey = live_valkey().await;
    let backend = ReleaseFails(valkey.store.clone());
    let got = with_extract_lock_impl(
        &backend,
        "abc",
        30,
        Duration::from_secs(5),
        Duration::from_millis(10),
        || async { Ok::<_, String>(None::<String>) },
        || async { Ok::<_, String>("work".to_owned()) },
    )
    .await
    .expect("work result survives a failed release");
    assert_eq!(got, "work");
}
