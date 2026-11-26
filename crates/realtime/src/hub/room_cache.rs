//! Per-room state cache fed by Valkey pub/sub.
//!
//! One subscriber task per room — one `SUBSCRIBE` connection each, dropped on
//! exit — keeps the cached [`RoomState`] fresh, so the ticker's 250 ms loop
//! reads memory instead of issuing a Valkey `GET` four times a second.
//! Subscribe and reconnect each start with one GET resync; afterwards full
//! messages update the cache with no GET, revision-only messages cost one
//! GET, and stale messages (revision <= cached) are ignored.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::RoomHub;
use super::backend::RoomBackend;
use crate::room::store::decode_state_message;
use bakawatch_schema::room::RoomState;
use futures_util::StreamExt as _;
use tokio::sync::{RwLock, watch};

/// Latest known room state per active room, plus each room's subscriber.
#[derive(Clone, Debug, Default)]
pub struct RoomCache {
    states: Arc<RwLock<HashMap<String, RoomState>>>,
    subs: Arc<Mutex<HashMap<String, tokio::task::AbortHandle>>>,
    announced: Arc<Mutex<HashMap<String, u64>>>,
}

impl RoomCache {
    /// Cached state, if any.
    pub async fn get(&self, room_id: &str) -> Option<RoomState> {
        self.states.read().await.get(room_id).cloned()
    }

    /// Record that this process fanned out the room at `revision` itself, so
    /// the ticker does not announce that revision again.
    pub fn note_announced(&self, room_id: &str, revision: u64) {
        let mut map = self
            .announced
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = map.entry(room_id.to_owned()).or_insert(revision);
        *entry = (*entry).max(revision);
    }

    /// The highest revision this process announced for the room, if any.
    pub fn announced_revision(&self, room_id: &str) -> Option<u64> {
        self.announced
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(room_id)
            .copied()
    }

    /// Store `state` when its revision is newer; stale (<= cached) loses.
    pub async fn insert_newer(&self, state: RoomState) -> bool {
        let mut map = self.states.write().await;
        if map
            .get(&state.room_id)
            .is_some_and(|old| old.revision >= state.revision)
        {
            return false;
        }
        map.insert(state.room_id.clone(), state);
        true
    }

    /// Live subscriber count (used by the unit tests).
    pub fn sub_count(&self) -> usize {
        self.subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Spawn the room's subscriber unless one runs: fake bus or live Valkey,
    /// same resync-then-listen semantics. Stops on shutdown or eviction.
    pub fn ensure_subscriber(&self, room_id: &str, state: &RoomHub) {
        if self
            .subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(room_id)
        {
            return;
        }
        let room = room_id.to_owned();
        let (cache, backend, shutdown) = (
            self.clone(),
            state.backend().clone(),
            state.shutdown_watcher(),
        );
        let handle = tokio::spawn(async move {
            live_subscriber(&room, &cache, &backend, shutdown).await;
        });
        self.subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(room_id.to_owned(), handle.abort_handle());
    }

    /// Abort the room's subscriber and drop its cached state.
    pub async fn evict(&self, room_id: &str) {
        if let Some(handle) = self
            .subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(room_id)
        {
            handle.abort();
        }
        self.states.write().await.remove(room_id);
        self.announced
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(room_id);
    }
}

/// Apply one pub/sub payload: inline state inserts when newer, a
/// revision-only message costs one GET, garbage warns and skips.
pub async fn apply_payload(room: &str, cache: &RoomCache, backend: &RoomBackend, payload: &str) {
    let Some((envelope_rev, inline)) = decode_state_message(payload) else {
        tracing::warn!("ignoring malformed room state message");
        return;
    };
    match inline {
        Some(state) => apply_inline(cache, state, envelope_rev).await,
        None => resync_from_store(room, cache, backend).await,
    }
}

/// Insert an inline state, warning when its revision disagrees with the
/// envelope's.
async fn apply_inline(cache: &RoomCache, state: RoomState, envelope_rev: u64) {
    if state.revision != envelope_rev {
        tracing::warn!("room state envelope revision mismatch");
    }
    cache.insert_newer(state).await;
}

/// Load the room from the store and insert it when newer.
async fn resync_from_store(room: &str, cache: &RoomCache, backend: &RoomBackend) {
    let Some(state) = backend.load(room).await else {
        return;
    };
    cache.insert_newer(state).await;
}

/// Live subscriber: one GET resync, then pub/sub until the connection drops,
/// then resync again. Exits on shutdown (dropping `PubSub` unsubscribes).
async fn live_subscriber(
    room: &str,
    cache: &RoomCache,
    backend: &RoomBackend,
    mut shutdown: watch::Receiver<bool>,
) {
    let store = backend.store().clone();
    loop {
        resync_from_store(room, cache, backend).await;
        let mut pubsub = match store.live.subscribe_room_state(room).await {
            Ok(pubsub) => pubsub,
            Err(err) => {
                tracing::warn!(%err, "room state pubsub connect failed");
                if shutdown_sleep(&mut shutdown).await {
                    return;
                }
                continue;
            }
        };
        let messages = Box::pin(pubsub.on_message());
        let stopped = drain_messages(
            messages,
            |msg| msg.get_payload::<String>().ok(),
            room,
            cache,
            backend,
            &mut shutdown,
        )
        .await;
        if stopped || *shutdown.borrow() {
            return;
        }
    }
}

/// Drain one subscription's messages into the cache: `true` means shutdown
/// fired, `false` that the stream ended (reconnect).
async fn drain_messages<S, I, F>(
    mut messages: S,
    payload_of: F,
    room: &str,
    cache: &RoomCache,
    backend: &RoomBackend,
    shutdown: &mut watch::Receiver<bool>,
) -> bool
where
    S: futures_util::Stream<Item = I> + Unpin,
    F: Fn(I) -> Option<String>,
{
    loop {
        tokio::select! {
            _ = shutdown.changed() => return true,
            msg = messages.next() => {
                let Some(msg) = msg else { return false };
                let Some(payload) = payload_of(msg) else { continue };
                apply_payload(room, cache, backend, &payload).await;
            }
        }
    }
}

/// Sleep 1 s unless shutdown fires; `true` means stop.
async fn shutdown_sleep(shutdown: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        _ = shutdown.changed() => true,
        () = tokio::time::sleep(Duration::from_secs(1)) => *shutdown.borrow(),
    }
}
