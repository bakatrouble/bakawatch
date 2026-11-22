//! yt-dlp backend tests against the in-process `Store`.
//!
//! These tests need a script-capable fake (lock acquire/renew/release,
//! lease track/write, reclaim scans, negative-cache read/write), so they
//! live here — where the `Store` test double lives —
//! and exercise the `bakasync-media` traits through it. Pure formula/table
//! tests stay in the media crate next to the code.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bakasync_domain::leases::LeaseBackend;
use bakasync_media::ytdlp::heartbeat::HeartbeatGuard;
use bakasync_media::ytdlp::lease::ResolveLease;
use bakasync_media::ytdlp::lock::{LockBackend, LockError, with_extract_lock_impl};
use bakasync_media::ytdlp::neg_cache::{
    GuardedExtractError, NegCacheBackend, fetch_with_neg_cache,
};
use bakasync_media::ytdlp::reclaim::{
    ReclaimDecision, ReclaimOutcome, reclaim_abandoned_resolves, spawn_reclaim_task,
    spawn_reclaim_task_with_shutdown,
};
use bakasync_store::test_helpers::{Kv, live_valkey};
use bakasync_store::valkey::Store;
use bakasync_store::valkey::keys;

/// The live Valkey store with a count of lease and lock renewals, so the
/// heartbeat tests can see the renewals happen (and stop). Every other call
/// goes straight to the store.
#[derive(Clone)]
struct CountingRenew {
    store: Store,
    renews: Arc<AtomicU64>,
}

impl CountingRenew {
    fn renew_count(&self) -> u64 {
        self.renews.load(Ordering::SeqCst)
    }
}

impl LockBackend for CountingRenew {
    type Error = <Store as LockBackend>::Error;

    async fn try_acquire(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, Self::Error> {
        LockBackend::try_acquire(&self.store, key, token, ttl_secs).await
    }

    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, Self::Error> {
        self.renews.fetch_add(1, Ordering::SeqCst);
        LockBackend::renew(&self.store, key, token, ttl_secs).await
    }

    async fn release(&self, key: &str, token: &str) -> Result<(), Self::Error> {
        LockBackend::release(&self.store, key, token).await
    }
}

impl LeaseBackend for CountingRenew {
    async fn write_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<(), Self::Error> {
        LeaseBackend::write_lease(&self.store, key, token, ttl_secs).await
    }

    async fn lease_owner(&self, key: &str) -> Result<Option<String>, Self::Error> {
        LeaseBackend::lease_owner(&self.store, key).await
    }

    async fn renew_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, Self::Error> {
        self.renews.fetch_add(1, Ordering::SeqCst);
        LeaseBackend::renew_lease(&self.store, key, token, ttl_secs).await
    }

    async fn release_lease(&self, key: &str, token: &str) -> Result<(), Self::Error> {
        LeaseBackend::release_lease(&self.store, key, token).await
    }

    async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), Self::Error> {
        LeaseBackend::track_pending(&self.store, member, set_ttl_secs).await
    }

    async fn untrack_pending(&self, member: &str) -> Result<(), Self::Error> {
        LeaseBackend::untrack_pending(&self.store, member).await
    }

    async fn pending_members(&self) -> Result<Vec<String>, Self::Error> {
        LeaseBackend::pending_members(&self.store).await
    }
}

#[tokio::test]
async fn heartbeat_renews_and_stops_on_drop() {
    let valkey = live_valkey().await;
    let backend = CountingRenew {
        store: valkey.store.clone(),
        renews: Arc::new(AtomicU64::new(0)),
    };
    assert!(backend.try_acquire("k", "t", 30).await.expect("acquire"));
    let guard = HeartbeatGuard::start(
        backend.clone(),
        "k".to_owned(),
        "t".to_owned(),
        30,
        Duration::from_millis(20),
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        backend.renew_count() >= 2,
        "heartbeat must renew, got {}",
        backend.renew_count()
    );
    drop(guard);
    let frozen = backend.renew_count();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(
        backend.renew_count(),
        frozen,
        "drop must stop the heartbeat"
    );
}

#[tokio::test]
async fn begin_registers_lease_and_member_then_finish_clears() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    let lease_key = keys::ytdlp_resolve_lease("r1", "i9");
    let guard =
        ResolveLease::begin_with(backend.clone(), "r1", "i9", 30, Duration::from_millis(20))
            .await
            .expect("begin");
    assert!(valkey.kv.get(&lease_key).await.is_some());
    assert!(
        valkey
            .kv
            .set_members(keys::ytdlp_pending_resolves())
            .await
            .contains(&"r1\ti9".to_owned())
    );
    assert!(
        valkey
            .kv
            .ttl(keys::ytdlp_pending_resolves())
            .await
            .unwrap_or(0)
            >= 59,
        "pending SET carries the doubled TTL"
    );
    guard.finish().await.expect("finish");
    assert!(valkey.kv.get(&lease_key).await.is_none());
    assert!(
        !valkey
            .kv
            .set_members(keys::ytdlp_pending_resolves())
            .await
            .contains(&"r1\ti9".to_owned())
    );
}

#[tokio::test]
async fn lease_heartbeat_renews_and_stops_on_drop() {
    let valkey = live_valkey().await;
    let backend = CountingRenew {
        store: valkey.store.clone(),
        renews: Arc::new(AtomicU64::new(0)),
    };
    let guard =
        ResolveLease::begin_with(backend.clone(), "r1", "i9", 30, Duration::from_millis(20))
            .await
            .expect("begin");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        backend.renew_count() >= 2,
        "heartbeat must renew, got {}",
        backend.renew_count()
    );
    drop(guard);
    let frozen = backend.renew_count();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(
        backend.renew_count(),
        frozen,
        "drop must stop the heartbeat"
    );
}

#[tokio::test]
async fn contention_waits_then_reads_cache() {
    use std::sync::Mutex;

    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    // Another "process" holds the lock; the shared cache fills later.
    backend
        .try_acquire("media:ytdlp:lock:abc", "holder", 30)
        .await
        .expect("holder acquires");
    let cache: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let work_ran = Arc::new(AtomicU64::new(0));
    let waiter = {
        let (backend, cache, work_ran) = (backend.clone(), cache.clone(), work_ran.clone());
        tokio::spawn(async move {
            with_extract_lock_impl(
                &backend,
                "abc",
                30,
                Duration::from_secs(5),
                Duration::from_millis(10),
                || {
                    let cache = cache.clone();
                    async move {
                        Ok::<_, bakasync_store::valkey::StoreError>(
                            cache.lock().expect("cache").clone(),
                        )
                    }
                },
                || {
                    work_ran.fetch_add(1, Ordering::SeqCst);
                    async { Ok::<_, bakasync_store::valkey::StoreError>("work".to_owned()) }
                },
            )
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    *cache.lock().expect("cache") = Some("cached".to_owned());
    backend
        .release("media:ytdlp:lock:abc", "holder")
        .await
        .expect("holder releases");
    let got = waiter.await.expect("waiter joins").expect("waiter wins");
    assert_eq!(got, "cached");
    assert_eq!(work_ran.load(Ordering::SeqCst), 0, "work must not run");
}

#[tokio::test]
async fn waiter_times_out_when_lock_never_clears() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    backend
        .try_acquire("media:ytdlp:lock:stuck", "holder", 30)
        .await
        .expect("holder acquires");
    let work_ran = Arc::new(AtomicU64::new(0));
    let err = with_extract_lock_impl(
        &backend,
        "stuck",
        30,
        Duration::from_millis(120),
        Duration::from_millis(10),
        || async { Ok::<_, bakasync_store::valkey::StoreError>(None::<String>) },
        || {
            work_ran.fetch_add(1, Ordering::SeqCst);
            async { Ok::<_, bakasync_store::valkey::StoreError>(String::new()) }
        },
    )
    .await
    .expect_err("budget must expire");
    assert!(matches!(err, LockError::Timeout));
    assert_eq!(work_ran.load(Ordering::SeqCst), 0, "work must not run");
}

async fn live_reason(kv: &Kv, hash: &str) -> Option<String> {
    kv.get(&keys::ytdlp_neg(hash)).await
}

#[tokio::test]
async fn hit_avoids_the_extract() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    backend
        .write_failure("abc", "network down")
        .await
        .expect("seed");
    let calls = Arc::new(AtomicU64::new(0));
    let err = fetch_with_neg_cache(&backend, "abc", || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Ok::<_, bakasync_store::valkey::StoreError>("unreachable".to_owned()) }
    })
    .await
    .expect_err("cached failure");
    assert!(matches!(err, GuardedExtractError::CachedFailure(reason) if reason == "network down"));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "extract must not run");
}

#[tokio::test]
async fn miss_runs_extract_and_caches_failure() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    let calls = Arc::new(AtomicU64::new(0));
    let err = fetch_with_neg_cache(&backend, "abc", || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Err::<String, String>("boom".to_owned()) }
    })
    .await
    .expect_err("fresh failure");
    assert!(matches!(err, GuardedExtractError::Extract(e) if e == "boom"));
    assert_eq!(
        live_reason(&valkey.kv, "abc").await.as_deref(),
        Some("\"boom\"")
    );
    // Second call hits the negative entry without running the extract.
    let err = fetch_with_neg_cache(&backend, "abc", || async {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok::<_, bakasync_store::valkey::StoreError>(String::new())
    })
    .await
    .expect_err("cached failure");
    assert!(matches!(err, GuardedExtractError::CachedFailure(_)));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "extract ran once");
}

#[tokio::test]
async fn success_is_never_cached() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    let got = fetch_with_neg_cache(&backend, "abc", || async {
        Ok::<_, bakasync_store::valkey::StoreError>("video".to_owned())
    })
    .await
    .expect("success passes through");
    assert_eq!(got, "video");
    assert_eq!(live_reason(&valkey.kv, "abc").await, None);
}

#[tokio::test]
async fn expired_entry_runs_the_extract() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    valkey.kv.set(&keys::ytdlp_neg("abc"), "stale").await;
    valkey.kv.del(&keys::ytdlp_neg("abc")).await;
    let got = fetch_with_neg_cache(&backend, "abc", || async {
        Ok::<_, bakasync_store::valkey::StoreError>("fresh".to_owned())
    })
    .await
    .expect("expired entry is ignored");
    assert_eq!(got, "fresh");
}

#[tokio::test]
async fn reclaim_marks_abandoned_and_drops_malformed() {
    use std::sync::Mutex;

    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    // Live lease: skipped. Missing lease: abandoned. Junk: dropped.
    valkey
        .kv
        .set_ex(&keys::ytdlp_resolve_lease("r1", "i1"), "holder", 30)
        .await;
    let pending = keys::ytdlp_pending_resolves();
    for member in ["r1\ti1", "r1\ti2", "junk-no-tab"] {
        valkey.kv.sadd(pending, member).await;
    }
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_in = seen.clone();
    let outcome = reclaim_abandoned_resolves(&backend, move |room, item| {
        let seen = seen_in.clone();
        async move {
            seen.lock().expect("seen").push((room, item));
            ReclaimDecision::MarkedError
        }
    })
    .await
    .expect("reclaim");
    assert_eq!(
        outcome,
        ReclaimOutcome {
            scanned: 3,
            abandoned: 1,
            requeued: 0,
            marked_error: 1,
            dropped_malformed: 1,
            dropped: 0,
        }
    );
    assert_eq!(
        *seen.lock().expect("seen"),
        [("r1".to_owned(), "i2".to_owned())]
    );
    // Only the live member remains tracked.
    assert_eq!(valkey.kv.set_members(pending).await, ["r1\ti1".to_owned()]);
}

#[tokio::test]
async fn reclaim_task_ticks_on_its_interval() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    valkey
        .kv
        .sadd(keys::ytdlp_pending_resolves(), "r9\ti9")
        .await;
    let ticks = Arc::new(AtomicU64::new(0));
    let ticks_in = ticks.clone();
    let handle = spawn_reclaim_task(backend, Duration::from_millis(10), move |_, _| {
        let ticks = ticks_in.clone();
        async move {
            ticks.fetch_add(1, Ordering::SeqCst);
            ReclaimDecision::Requeued
        }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    handle.abort();
    assert!(
        ticks.load(Ordering::SeqCst) >= 1,
        "the interval task must tick"
    );
}

#[tokio::test]
async fn reclaim_task_with_shutdown_stops_on_signal() {
    let valkey = live_valkey().await;
    let backend = valkey.store.clone();
    valkey
        .kv
        .sadd(keys::ytdlp_pending_resolves(), "r9\ti9")
        .await;
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let ticks = Arc::new(AtomicU64::new(0));
    let ticks_in = ticks.clone();
    let handle = spawn_reclaim_task_with_shutdown(
        backend,
        Duration::from_millis(10),
        shutdown_rx,
        move |_, _| {
            let ticks = ticks_in.clone();
            async move {
                ticks.fetch_add(1, Ordering::SeqCst);
                ReclaimDecision::Requeued
            }
        },
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        ticks.load(Ordering::SeqCst) >= 1,
        "the task must tick before shutdown"
    );
    shutdown_tx.send(true).expect("shutdown sends");
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("the task must stop on shutdown")
        .expect("task joins");
}
