//! The per-room commit lock, `room:{id}:cas-lock`, taken with Redlock
//! (the `rslock` crate, one Valkey instance, so the quorum is one).
//!
//! One commit (or one locked read-modify-write) runs at a time per room. Three
//! rules keep it sound when a holder is slow:
//!
//! - **Heartbeat.** While the holder runs, a task extends the lock every third
//!   of [`ROOM_LOCK_TTL`]. A slow SQL commit does not expire the lock. Only a
//!   holder that stops running (a process stall longer than the TTL) loses it.
//! - **Token checks.** The commit script refuses to write unless the lock still
//!   holds the caller's token, and the caller checks it before its durable
//!   write too. A holder whose lock expired therefore writes no Valkey state.
//! - **Token-checked release.** `rslock` deletes the key only while it holds
//!   the holder's value, so a holder that outlived its TTL cannot delete the
//!   lock of the writer that took over.
//!
//! The lock value is 20 random bytes. Scripts see it as lowercase hex (the
//! `token` of a [`RoomLock`]), because the store's string arguments are UTF-8.
//!
//! A busy lock is waited for (`rslock` retries, bounded by [`ROOM_LOCK_WAIT`])
//! instead of being reported as a lost race, so queued writers do not spend the
//! caller's conflict budget.

use std::time::Duration;

use rslock::{Lock, LockManager};
use tokio::task::JoinHandle;
use tokio::time::sleep;

use super::LiveRoomsRepo;
use crate::room_state::RoomStoreError;
use crate::valkey::{StoreError, keys};

/// TTL of the lock, extended by the holder's heartbeat. It bounds how long a
/// stalled or crashed holder can block the room.
pub(crate) const ROOM_LOCK_TTL: Duration = Duration::from_secs(5);

/// How long a writer waits for a busy lock before it reports the room busy.
pub(crate) const ROOM_LOCK_WAIT: Duration = Duration::from_secs(10);

/// Whether the lock at KEYS[1] holds the hex token in ARGV[1]. Returns 1 or 0.
const LOCK_HELD_SCRIPT: &str = r"
local held = redis.call('GET', KEYS[1])
if held and (string.gsub(held, '.', function(c) return string.format('%02x', string.byte(c)) end)) == ARGV[1] then
  return 1
end
return 0
";

/// A held room lock: the `rslock` handle, its hex token, and the heartbeat
/// that keeps the TTL alive. Dropping it stops the heartbeat;
/// [`LiveRoomsRepo::release_room_lock`] also deletes the key.
#[derive(Debug)]
pub(crate) struct RoomLock {
    manager: LockManager,
    lock: Lock,
    /// The lock value as lowercase hex: what the commit script compares.
    pub(crate) token: String,
    heartbeat: JoinHandle<()>,
}

impl Drop for RoomLock {
    fn drop(&mut self) {
        self.heartbeat.abort();
    }
}

/// Lowercase hex of `bytes`.
#[must_use]
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

fn lock_error(err: &rslock::LockError) -> RoomStoreError {
    RoomStoreError::Store(StoreError::client_detail("room lock", err.to_string()))
}

impl LiveRoomsRepo {
    /// Take the room's commit lock, waiting up to [`ROOM_LOCK_WAIT`].
    /// `Ok(None)` when it stayed busy for the whole wait.
    ///
    /// # Errors
    ///
    /// A Valkey failure while acquiring.
    pub(crate) async fn acquire_room_lock(
        &self,
        room_id: &str,
    ) -> Result<Option<RoomLock>, RoomStoreError> {
        // `rslock` writes the resource name itself, so it gets the prefixed key
        // (what `eval` derives from the same name for the scripts).
        let resource = self.cache.prefixed(&keys::room_cas_lock(room_id));
        let manager = self.locks.clone();
        let acquired = tokio::time::timeout(
            ROOM_LOCK_WAIT,
            manager.acquire_no_guard(resource.as_str(), ROOM_LOCK_TTL),
        )
        .await;
        let lock = match acquired {
            Err(_elapsed) => return Ok(None),
            Ok(Err(err)) => return Err(lock_error(&err)),
            Ok(Ok(lock)) => lock,
        };
        let token = hex(&lock.val);
        let heartbeat = start_heartbeat(manager.clone(), lock.resource.clone(), lock.val.clone());
        Ok(Some(RoomLock {
            manager,
            lock,
            token,
            heartbeat,
        }))
    }

    /// Whether the room's lock is still held under the hex `token`.
    pub(crate) async fn room_lock_held(
        &self,
        room_id: &str,
        token: &str,
    ) -> Result<bool, RoomStoreError> {
        let key = keys::room_cas_lock(room_id);
        let held: i64 = self.cache.eval(LOCK_HELD_SCRIPT, &[&key], &[token]).await?;
        Ok(held == 1)
    }

    /// Stop the heartbeat and delete the lock, only while it holds our value.
    pub(crate) async fn release_room_lock(&self, lock: RoomLock) {
        lock.heartbeat.abort();
        lock.manager.unlock(&lock.lock).await;
    }
}

/// Extend the lock every third of its TTL until the holder's handle is dropped
/// (which aborts this task). A failed extension is logged and retried on the
/// next tick: a lost lock shows up at the next commit's token check.
fn start_heartbeat(manager: LockManager, resource: Vec<u8>, val: Vec<u8>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            sleep(ROOM_LOCK_TTL / 3).await;
            let lock = Lock {
                resource: resource.clone(),
                val: val.clone(),
                validity_time: 0,
                lock_manager: manager.clone(),
            };
            if let Err(err) = manager.extend(&lock, ROOM_LOCK_TTL).await {
                tracing::warn!(%err, "room commit lock extension failed; retrying");
            }
        }
    })
}
