//! yt-dlp backend tests against the live `Store` (lease and lock repo,
//! negative-cache repo), on a per-test Valkey keyspace.
//!
//! These tests need a script-capable backend (lock acquire/renew/release,
//! lease track/write, reclaim scans, negative-cache read/write), so they
//! exercise the `bakawatch-media` traits through the live store's repos.
//! Pure formula/table tests stay in the media crate next to the code.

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

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bakawatch_media::ytdlp::heartbeat::HeartbeatGuard;
use bakawatch_media::ytdlp::lease::ResolveLease;
use bakawatch_media::ytdlp::lock::{LockError, with_extract_lock_impl};
use bakawatch_media::ytdlp::neg_cache::{GuardedExtractError, fetch_with_neg_cache};
use bakawatch_media::ytdlp::reclaim::{
    ReclaimDecision, ReclaimOutcome, reclaim_abandoned_resolves, spawn_reclaim_task,
    spawn_reclaim_task_with_shutdown,
};
use bakawatch_store::test_helpers::{LiveValkey, live_sql, live_valkey};
use bakawatch_store::valkey::keys;

/// A live `Store` on a fresh keyspace, paired with the raw command handle on
/// the same keyspace. The heartbeat tests read lock and lease TTLs through
/// it, since a renewal shows up as the TTL going back up to the full value.
async fn live_repos() -> (bakawatch_store::Store, LiveValkey) {
    let valkey = live_valkey().await;
    let sql = live_sql(&valkey.store).await;
    (
        bakawatch_store::Store::from_parts(valkey.store.clone(), sql),
        valkey,
    )
}

#[tokio::test]
async fn heartbeat_renews_and_stops_on_drop() {
    let (store, valkey) = live_repos().await;
    let backend = store.leases.clone();
    assert!(backend.try_acquire("k", "t", 30).await.expect("acquire"));
    // Shorten the TTL so a renewal is visible as the TTL growing back.
    valkey.kv.expire("k", 2).await;
    let guard = HeartbeatGuard::start(
        store.clone(),
        "k".to_owned(),
        "t".to_owned(),
        30,
        Duration::from_millis(20),
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let renewed = valkey.kv.ttl("k").await.expect("lock has a TTL");
    assert!(renewed > 2, "heartbeat must renew, ttl stayed at {renewed}");
    drop(guard);
    valkey.kv.expire("k", 2).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    let after = valkey.kv.ttl("k").await.expect("lock has a TTL");
    assert!(
        after <= 2,
        "drop must stop the heartbeat, ttl grew to {after}"
    );
}

#[tokio::test]
async fn begin_registers_lease_and_member_then_finish_clears() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let backend = store.leases.clone();
    let lease_key = keys::ytdlp_resolve_lease("r1", "i9");
    let guard = ResolveLease::begin_with(store.clone(), "r1", "i9", 30, Duration::from_millis(20))
        .await
        .expect("begin");
    assert!(
        backend
            .lease_owner(&lease_key)
            .await
            .expect("owner")
            .is_some()
    );
    assert!(
        backend
            .pending_members()
            .await
            .expect("pending")
            .contains(&"r1\ti9".to_owned())
    );
    guard.finish().await.expect("finish");
    assert!(
        backend
            .lease_owner(&lease_key)
            .await
            .expect("owner")
            .is_none()
    );
    assert!(
        !backend
            .pending_members()
            .await
            .expect("pending")
            .contains(&"r1\ti9".to_owned())
    );
}

#[tokio::test]
async fn lease_heartbeat_renews_and_stops_on_drop() {
    let (store, valkey) = live_repos().await;
    let lease_key = keys::ytdlp_resolve_lease("r1", "i9");
    let guard = ResolveLease::begin_with(store.clone(), "r1", "i9", 30, Duration::from_millis(20))
        .await
        .expect("begin");
    valkey.kv.expire(&lease_key, 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let renewed = valkey.kv.ttl(&lease_key).await.expect("lease has a TTL");
    assert!(renewed > 2, "heartbeat must renew, ttl stayed at {renewed}");
    drop(guard);
    valkey.kv.expire(&lease_key, 2).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    let after = valkey.kv.ttl(&lease_key).await.expect("lease has a TTL");
    assert!(
        after <= 2,
        "drop must stop the heartbeat, ttl grew to {after}"
    );
}

#[tokio::test]
async fn contention_waits_then_reads_cache() {
    use std::sync::Mutex;

    let store = bakawatch_store::test_helpers::live_store().await;
    let backend = store.leases.clone();
    // Another "process" holds the lock; the shared cache fills later.
    backend
        .try_acquire("media:ytdlp:lock:abc", "holder", 30)
        .await
        .expect("holder acquires");
    let cache: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let work_ran = Arc::new(AtomicU64::new(0));
    let waiter = {
        let (lock_store, cache, work_ran) = (store.clone(), cache.clone(), work_ran.clone());
        tokio::spawn(async move {
            with_extract_lock_impl(
                &lock_store,
                "abc",
                30,
                Duration::from_secs(5),
                Duration::from_millis(10),
                || {
                    let cache = cache.clone();
                    async move {
                        Ok::<_, bakawatch_store::valkey::StoreError>(
                            cache.lock().expect("cache").clone(),
                        )
                    }
                },
                || {
                    work_ran.fetch_add(1, Ordering::SeqCst);
                    async { Ok::<_, bakawatch_store::valkey::StoreError>("work".to_owned()) }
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
    let store = bakawatch_store::test_helpers::live_store().await;
    let backend = store.leases.clone();
    backend
        .try_acquire("media:ytdlp:lock:stuck", "holder", 30)
        .await
        .expect("holder acquires");
    let work_ran = Arc::new(AtomicU64::new(0));
    let err = with_extract_lock_impl(
        &store,
        "stuck",
        30,
        Duration::from_millis(120),
        Duration::from_millis(10),
        || async { Ok::<_, bakawatch_store::valkey::StoreError>(None::<String>) },
        || {
            work_ran.fetch_add(1, Ordering::SeqCst);
            async { Ok::<_, bakawatch_store::valkey::StoreError>(String::new()) }
        },
    )
    .await
    .expect_err("budget must expire");
    assert!(matches!(err, LockError::Timeout));
    assert_eq!(work_ran.load(Ordering::SeqCst), 0, "work must not run");
}

#[tokio::test]
async fn hit_avoids_the_extract() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let media = store.media.clone();
    media
        .write_failure("abc", "network down")
        .await
        .expect("seed");
    let calls = Arc::new(AtomicU64::new(0));
    let err = fetch_with_neg_cache(&store, "abc", || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Ok::<_, bakawatch_store::valkey::StoreError>("unreachable".to_owned()) }
    })
    .await
    .expect_err("cached failure");
    assert!(matches!(err, GuardedExtractError::CachedFailure(reason) if reason == "network down"));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "extract must not run");
}

#[tokio::test]
async fn miss_runs_extract_and_caches_failure() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let media = store.media.clone();
    let calls = Arc::new(AtomicU64::new(0));
    let err = fetch_with_neg_cache(&store, "abc", || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Err::<String, String>("boom".to_owned()) }
    })
    .await
    .expect_err("fresh failure");
    assert!(matches!(err, GuardedExtractError::Extract(e) if e == "boom"));
    assert_eq!(
        media.read_failure("abc").await.expect("read").as_deref(),
        Some("\"boom\"")
    );
    // Second call hits the negative entry without running the extract.
    let err = fetch_with_neg_cache(&store, "abc", || async {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok::<_, bakawatch_store::valkey::StoreError>(String::new())
    })
    .await
    .expect_err("cached failure");
    assert!(matches!(err, GuardedExtractError::CachedFailure(_)));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "extract ran once");
}

#[tokio::test]
async fn success_is_never_cached() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let media = store.media.clone();
    let got = fetch_with_neg_cache(&store, "abc", || async {
        Ok::<_, bakawatch_store::valkey::StoreError>("video".to_owned())
    })
    .await
    .expect("success passes through");
    assert_eq!(got, "video");
    assert_eq!(media.read_failure("abc").await.expect("read"), None);
}

#[tokio::test]
async fn expired_entry_runs_the_extract() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let media = store.media.clone();
    // The entry is removed before the lookup, so the extract runs.
    media.write_failure("abc", "stale").await.expect("seed");
    store
        .live
        .delete_keys(&[keys::ytdlp_neg("abc")])
        .await
        .expect("expire");
    let got = fetch_with_neg_cache(&store, "abc", || async {
        Ok::<_, bakawatch_store::valkey::StoreError>("fresh".to_owned())
    })
    .await
    .expect("expired entry is ignored");
    assert_eq!(got, "fresh");
}

#[tokio::test]
async fn reclaim_marks_abandoned_and_drops_malformed() {
    use std::sync::Mutex;

    let store = bakawatch_store::test_helpers::live_store().await;
    let backend = store.leases.clone();
    // Live lease: skipped. Missing lease: abandoned. Junk: dropped.
    backend
        .write_lease(&keys::ytdlp_resolve_lease("r1", "i1"), "holder", 30)
        .await
        .expect("lease");
    for member in ["r1\ti1", "r1\ti2", "junk-no-tab"] {
        backend.track_pending(member, 60).await.expect("track");
    }
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_in = seen.clone();
    let outcome = reclaim_abandoned_resolves(&store, move |room, item| {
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
    assert_eq!(
        backend.pending_members().await.expect("pending"),
        ["r1\ti1".to_owned()]
    );
}

#[tokio::test]
async fn reclaim_task_ticks_on_its_interval() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let backend = store.leases.clone();
    backend.track_pending("r9\ti9", 60).await.expect("track");
    let ticks = Arc::new(AtomicU64::new(0));
    let ticks_in = ticks.clone();
    let handle = spawn_reclaim_task(store.clone(), Duration::from_millis(10), move |_, _| {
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
    let store = bakawatch_store::test_helpers::live_store().await;
    let backend = store.leases.clone();
    backend.track_pending("r9\ti9", 60).await.expect("track");
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let ticks = Arc::new(AtomicU64::new(0));
    let ticks_in = ticks.clone();
    let handle = spawn_reclaim_task_with_shutdown(
        store.clone(),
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
