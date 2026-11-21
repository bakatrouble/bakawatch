//! yt-dlp backend tests against the in-process `KevyStore` (SYNC-206).
//!
//! These tests need a script-capable fake (lock acquire/renew/release,
//! lease track/write, reclaim scans, negative-cache read/write), so they
//! live here in the monolith — where the `KevyStore` test double lives —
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

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bakasync::media::ytdlp::heartbeat::HeartbeatGuard;
use bakasync::media::ytdlp::lease::ResolveLease;
use bakasync::media::ytdlp::lock::{LockBackend, LockError, with_extract_lock_impl};
use bakasync::media::ytdlp::neg_cache::{
    GuardedExtractError, NegCacheBackend, fetch_with_neg_cache,
};
use bakasync::media::ytdlp::reclaim::{
    ReclaimDecision, ReclaimOutcome, reclaim_abandoned_resolves, spawn_reclaim_task,
    spawn_reclaim_task_with_shutdown,
};
use bakasync::storage::valkey::keys;
use support::kevy_store::KevyStore;

#[tokio::test]
async fn heartbeat_renews_and_stops_on_drop() {
    let backend = KevyStore::default();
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
    let backend = KevyStore::default();
    let lease_key = keys::ytdlp_resolve_lease("r1", "i9");
    let guard =
        ResolveLease::begin_with(backend.clone(), "r1", "i9", 30, Duration::from_millis(20))
            .await
            .expect("begin");
    assert!(backend.get(&lease_key).is_some());
    assert!(
        backend
            .set_members(keys::ytdlp_pending_resolves())
            .contains(&"r1\ti9".to_owned())
    );
    assert!(
        backend.ttl(keys::ytdlp_pending_resolves()).unwrap_or(0) >= 59,
        "pending SET carries the doubled TTL"
    );
    guard.finish().await.expect("finish");
    assert!(backend.get(&lease_key).is_none());
    assert!(
        !backend
            .set_members(keys::ytdlp_pending_resolves())
            .contains(&"r1\ti9".to_owned())
    );
}

#[tokio::test]
async fn lease_heartbeat_renews_and_stops_on_drop() {
    let backend = KevyStore::default();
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

    let backend = KevyStore::default();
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
                    async move { Ok::<_, String>(cache.lock().expect("cache").clone()) }
                },
                || {
                    work_ran.fetch_add(1, Ordering::SeqCst);
                    async { Ok::<_, String>("work".to_owned()) }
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
    let backend = KevyStore::default();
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
        || async { Ok::<_, String>(None::<String>) },
        || {
            work_ran.fetch_add(1, Ordering::SeqCst);
            async { Ok::<_, String>(String::new()) }
        },
    )
    .await
    .expect_err("budget must expire");
    assert!(matches!(err, LockError::Timeout));
    assert_eq!(work_ran.load(Ordering::SeqCst), 0, "work must not run");
}

fn live_reason(backend: &KevyStore, hash: &str) -> Option<String> {
    backend.get(&keys::ytdlp_neg(hash))
}

#[tokio::test]
async fn hit_avoids_the_extract() {
    let backend = KevyStore::default();
    backend
        .write_failure("abc", "network down")
        .await
        .expect("seed");
    let calls = Arc::new(AtomicU64::new(0));
    let err = fetch_with_neg_cache(&backend, "abc", || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Ok::<_, String>("unreachable".to_owned()) }
    })
    .await
    .expect_err("cached failure");
    assert!(matches!(err, GuardedExtractError::CachedFailure(reason) if reason == "network down"));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "extract must not run");
}

#[tokio::test]
async fn miss_runs_extract_and_caches_failure() {
    let backend = KevyStore::default();
    let calls = Arc::new(AtomicU64::new(0));
    let err = fetch_with_neg_cache(&backend, "abc", || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Err::<String, String>("boom".to_owned()) }
    })
    .await
    .expect_err("fresh failure");
    assert!(matches!(err, GuardedExtractError::Extract(e) if e == "boom"));
    assert_eq!(live_reason(&backend, "abc").as_deref(), Some("\"boom\""));
    // Second call hits the negative entry without running the extract.
    let err = fetch_with_neg_cache(&backend, "abc", || async {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok::<_, String>(String::new())
    })
    .await
    .expect_err("cached failure");
    assert!(matches!(err, GuardedExtractError::CachedFailure(_)));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "extract ran once");
}

#[tokio::test]
async fn success_is_never_cached() {
    let backend = KevyStore::default();
    let got = fetch_with_neg_cache(&backend, "abc", || async {
        Ok::<_, String>("video".to_owned())
    })
    .await
    .expect("success passes through");
    assert_eq!(got, "video");
    assert_eq!(live_reason(&backend, "abc"), None);
}

#[tokio::test]
async fn expired_entry_runs_the_extract() {
    let backend = KevyStore::default();
    backend.set(&keys::ytdlp_neg("abc"), "stale");
    backend.del(&keys::ytdlp_neg("abc"));
    let got = fetch_with_neg_cache(&backend, "abc", || async {
        Ok::<_, String>("fresh".to_owned())
    })
    .await
    .expect("expired entry is ignored");
    assert_eq!(got, "fresh");
}

#[tokio::test]
async fn reclaim_marks_abandoned_and_drops_malformed() {
    use std::sync::Mutex;

    let backend = KevyStore::default();
    // Live lease: skipped. Missing lease: abandoned. Junk: dropped.
    backend.set_ex(&keys::ytdlp_resolve_lease("r1", "i1"), "holder", 30);
    let pending = keys::ytdlp_pending_resolves();
    for member in ["r1\ti1", "r1\ti2", "junk-no-tab"] {
        backend.sadd(pending, member);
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
    assert_eq!(backend.set_members(pending), ["r1\ti1".to_owned()]);
}

#[tokio::test]
async fn reclaim_task_ticks_on_its_interval() {
    let backend = KevyStore::default();
    backend.sadd(keys::ytdlp_pending_resolves(), "r9\ti9");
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
    let backend = KevyStore::default();
    backend.sadd(keys::ytdlp_pending_resolves(), "r9\ti9");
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
