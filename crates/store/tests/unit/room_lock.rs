//! The per-room commit lock against live Valkey: queued writers all apply, a
//! commit between the two reads of `get_state` is retried, a holder whose lock
//! expired cannot write, a slow holder keeps its lock past the TTL, and a late
//! release never deletes another holder's lock.

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState, create_room_state};
use bakawatch_store::Store;
use bakawatch_store::room_state::{CasOutcome, LockedUpdate};
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::{LiveValkey, live_sql, live_valkey, valkey_test_url};
use bakawatch_store::valkey::keys;

const NOW: i64 = 1_700_000_000_000;

fn item(id: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        name: id.to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        source_url: "https://cdn.example/clip.mp4".to_owned(),
        ..Default::default()
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

async fn fixture(valkey: &LiveValkey, slug: &str) -> Store {
    let sql: SqlStore = live_sql(&valkey.store).await;
    let store = Store::from_parts(valkey.store.clone(), sql);
    store
        .live
        .put_state(&create_room_state(slug, "owner-1", OwnerKind::User, NOW))
        .await
        .expect("seed");
    store
}

/// Append one item under the room lock.
async fn add_item(store: &Store, slug: &str, id: &str) -> LockedUpdate<(), Infallible> {
    store
        .live
        .update_locked(slug, |room: &mut RoomState| {
            room.playlist.push(item(id));
            room.structural_revision = room.structural_revision.saturating_add(1);
            Ok::<(), Infallible>(())
        })
        .await
        .expect("locked update")
}

/// Sixteen writers queue on one room. Each applies exactly once: no writer
/// gives up on a busy lock, no update is lost, and every writer moves the
/// fence and the structural counter once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sixteen_writers_on_one_room_all_apply_once() {
    let valkey = live_valkey().await;
    let store = fixture(&valkey, "busy-room").await;
    let before = store
        .live
        .get_state("busy-room")
        .await
        .expect("read")
        .expect("room");
    let mut writers = Vec::new();
    for n in 0..16 {
        let store = store.clone();
        writers.push(tokio::spawn(async move {
            add_item(&store, "busy-room", &format!("w{n}")).await
        }));
    }
    for writer in writers {
        match writer.await.expect("join") {
            LockedUpdate::Applied(..) => {}
            other => panic!("a queued writer did not apply: {other:?}"),
        }
    }
    let room = store
        .live
        .get_state("busy-room")
        .await
        .expect("read")
        .expect("room");
    let mut ids: Vec<&str> = room.playlist.iter().map(|item| item.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(
        room.playlist.len(),
        16,
        "a writer's item was lost or replayed"
    );
    assert_eq!(ids.len(), 16, "an item was stored twice");
    assert_eq!(
        room.revision,
        before.revision + 16,
        "one fence move per writer"
    );
    assert_eq!(
        room.structural_revision,
        before.structural_revision + 16,
        "one structural bump per writer"
    );
}

/// A commit lands between `get_state`'s row read and its fence read. The read
/// must notice the moved fence and read again, so it returns the state after
/// that commit (with the item), not the old row paired with the new fence.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commit_between_the_reads_is_retried() {
    let valkey = live_valkey().await;
    let store = fixture(&valkey, "torn-room").await;
    let calls = Arc::new(AtomicUsize::new(0));
    let hook_calls = calls.clone();
    let hook_store = store.clone();
    let room = store
        .live
        .get_state_after_row("torn-room", move || {
            let n = hook_calls.fetch_add(1, Ordering::SeqCst);
            let commit_store = hook_store.clone();
            async move {
                if n == 0 {
                    let _ = add_item(&commit_store, "torn-room", "late").await;
                }
            }
        })
        .await
        .expect("read")
        .expect("room");
    assert!(calls.load(Ordering::SeqCst) >= 2, "the read did not retry");
    assert!(
        room.playlist.iter().any(|item| item.id == "late"),
        "the read returned the row from before the commit"
    );
}

/// A holder whose lock expired (it stalled past the TTL) resumes and tries to
/// commit against the current fence. The commit must be refused: its token no
/// longer holds the lock. A live lock held by someone else refuses it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_holder_whose_lock_expired_cannot_write() {
    let valkey = live_valkey().await;
    let store = fixture(&valkey, "stalled-room").await;
    let lock_key = keys::room_cas_lock("stalled-room");

    // Another writer holds the lock, live: the stalled holder is refused.
    valkey.kv.set_ex(&lock_key, "other-writer", 30).await;
    let stalled = hex(b"stalled-holder");
    let current = store
        .live
        .get_state("stalled-room")
        .await
        .expect("read")
        .expect("room");
    let mut attempt = current.clone();
    attempt.playlist.push(item("while-held"));
    let refused = store
        .live
        .cas_state_as_holder("stalled-room", &stalled, current.revision, attempt)
        .await
        .expect("commit");
    assert!(
        matches!(refused, CasOutcome::Conflict(_)),
        "a holder without the lock was let in"
    );

    // The stalled holder's lock expires; a new writer takes the room and commits.
    valkey.kv.del(&lock_key).await;
    valkey.kv.set_ex(&lock_key, "stalled-holder", 1).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(
        !valkey.kv.has_key(&lock_key).await,
        "the lock should have expired"
    );
    match add_item(&store, "stalled-room", "new").await {
        LockedUpdate::Applied(..) => {}
        other => panic!("the new writer did not apply: {other:?}"),
    }

    // The stalled holder resumes with the fence as it is now, so only the lock
    // check can refuse it.
    let now = store
        .live
        .get_state("stalled-room")
        .await
        .expect("read")
        .expect("room");
    let mut late = now.clone();
    late.playlist.push(item("stalled-late"));
    let outcome = store
        .live
        .cas_state_as_holder("stalled-room", &stalled, now.revision, late)
        .await
        .expect("commit");
    assert!(
        matches!(outcome, CasOutcome::Conflict(_)),
        "a holder whose lock expired wrote to the room"
    );
    let room = store
        .live
        .get_state("stalled-room")
        .await
        .expect("read")
        .expect("room");
    assert!(
        !room.playlist.iter().any(|item| item.id == "stalled-late"),
        "the stalled holder's item reached the room"
    );
    assert!(room.playlist.iter().any(|item| item.id == "new"));
}

/// A holder that runs past the lock TTL keeps its lock: the heartbeat extends
/// it. A second writer waits, and it applies only after the slow holder has
/// committed. Without the heartbeat the second writer would take the lock at
/// the TTL and the slow holder's commit would be refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_holder_keeps_its_lock_past_the_ttl() {
    let valkey = live_valkey().await;
    let store = fixture(&valkey, "slow-room").await;
    let slow_store = store.clone();
    // The holder blocks its own thread (a slow mutation). It runs under
    // `block_on` on a blocking thread, so the heartbeat it spawns is scheduled
    // on the runtime's workers. A task blocked in its worker would starve.
    let handle = tokio::runtime::Handle::current();
    let slow = tokio::task::spawn_blocking(move || {
        handle.block_on(async move {
            slow_store
                .live
                .update_locked("slow-room", |room: &mut RoomState| {
                    // Longer than the TTL: the lock must survive by heartbeat.
                    std::thread::sleep(Duration::from_secs(7));
                    room.playlist.push(item("slow"));
                    Ok::<(), Infallible>(())
                })
                .await
        })
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    match add_item(&store, "slow-room", "fast").await {
        LockedUpdate::Applied(..) => {}
        other => panic!("the waiting writer did not apply: {other:?}"),
    }
    match slow.await.expect("join").expect("slow update") {
        LockedUpdate::Applied(..) => {}
        other => panic!("the slow holder's commit was refused: {other:?}"),
    }
    let room = store
        .live
        .get_state("slow-room")
        .await
        .expect("read")
        .expect("room");
    assert!(room.playlist.iter().any(|item| item.id == "slow"));
    assert!(room.playlist.iter().any(|item| item.id == "fast"));
}

/// A holder whose lock expired releases late: its release must not delete the
/// lock a newer holder took over. Release is compare-and-delete in Valkey.
#[tokio::test]
async fn a_late_release_does_not_take_over_the_lock() {
    let valkey = live_valkey().await;
    let resource = valkey.store.prefixed(&keys::room_cas_lock("release-room"));
    let client = redis::Client::open(valkey_test_url()).expect("client");
    let manager = rslock::LockManager::from_clients(vec![client]);

    let old = manager
        .lock(resource.as_str(), Duration::from_secs(1))
        .await
        .expect("first holder");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let new = manager
        .lock(resource.as_str(), Duration::from_secs(30))
        .await
        .expect("second holder takes the expired lock");
    manager.unlock(&old).await;
    assert_eq!(
        manager.is_freed(&new).await.ok(),
        Some(false),
        "the expired holder's release deleted the new holder's lock"
    );
    manager.unlock(&new).await;
}

/// The durable write of a commit comes before the Valkey script, inside one
/// SQL transaction. When the script refuses (a writer that ignored the lock
/// moved the live fence), the transaction rolls back: the SQL row keeps its
/// playlist, and the caller gets a conflict, not an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_script_rolls_the_durable_write_back() {
    let valkey = live_valkey().await;
    let store = fixture(&valkey, "refused-room").await;
    let lock_key = keys::room_cas_lock("refused-room");
    let state_key = keys::room_state("refused-room");
    valkey.kv.set_ex(&lock_key, "refused-holder", 30).await;
    let token = hex(b"refused-holder");
    let current = store
        .live
        .get_state("refused-room")
        .await
        .expect("read")
        .expect("room");
    let mut attempt = current.clone();
    attempt.playlist.push(item("rolled-back"));

    // The fence moves under the holder: the live half at revision + 1.
    let mut moved = bakawatch_schema::room::split::split(&current).ephemeral;
    moved.revision = current.revision.saturating_add(1);
    let moved_json = serde_json::to_string(&moved).expect("json");
    let kv = valkey.kv.clone();
    let outcome = store
        .live
        .cas_state_as_holder_paused(
            "refused-room",
            &token,
            current.revision,
            attempt,
            move || async move { kv.set(&state_key, &moved_json).await },
        )
        .await
        .expect("a refused script is a conflict, not an error");
    assert!(
        matches!(outcome, CasOutcome::Conflict(_)),
        "the script accepted a stale fence"
    );
    let room = store
        .live
        .get_state("refused-room")
        .await
        .expect("read")
        .expect("room");
    assert!(
        !room.playlist.iter().any(|item| item.id == "rolled-back"),
        "the durable write of a refused commit was not rolled back"
    );
}
