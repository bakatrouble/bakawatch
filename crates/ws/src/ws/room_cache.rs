//! Per-room state cache fed by Valkey pub/sub (SYNC-112).
//!
//! One subscriber task per room — one `SUBSCRIBE` connection each, dropped on
//! exit — keeps the cached [`RoomState`] fresh, so the ticker's 250 ms loop
//! reads memory instead of issuing a Valkey `GET` four times a second.
//! Subscribe and reconnect each start with one GET resync; afterwards full
//! messages update the cache with no GET, revision-only messages cost one
//! GET, and stale messages (revision <= cached) are ignored. The fake
//! backend mirrors this on an in-memory broadcast bus with the same channel
//! (`room:{id}:state`) and payload rules ([`decode_state_message`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt as _;
use tokio::sync::{RwLock, watch};
// SYNC-223: `broadcast` only feeds the `Fake` subscriber (behind `test-helpers`).
#[cfg(any(test, feature = "test-helpers"))]
use tokio::sync::broadcast;

use super::{RoomBackend, WsState};
// SYNC-223: `FakeStore` is test-only behind `test-helpers`.
#[cfg(any(test, feature = "test-helpers"))]
use crate::realtime::dispatch::FakeStore;
use crate::realtime::state::RoomState;
use crate::realtime::store::decode_state_message;
use bakasync_store::valkey::keys;

/// Latest known room state per active room, plus each room's subscriber.
#[derive(Clone, Debug, Default)]
pub struct RoomCache {
    states: Arc<RwLock<HashMap<String, RoomState>>>,
    subs: Arc<Mutex<HashMap<String, tokio::task::AbortHandle>>>,
}

impl RoomCache {
    /// Cached state, if any.
    pub async fn get(&self, room_id: &str) -> Option<RoomState> {
        self.states.read().await.get(room_id).cloned()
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

    /// Live subscriber count (tests).
    #[cfg(test)]
    pub(crate) fn sub_count(&self) -> usize {
        self.subs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Spawn the room's subscriber unless one runs: fake bus or live Valkey,
    /// same resync-then-listen semantics. Stops on shutdown or eviction.
    pub fn ensure_subscriber(&self, room_id: &str, state: &WsState) {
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
        let handle = match state.backend() {
            #[cfg(any(test, feature = "test-helpers"))]
            RoomBackend::Fake(fake) => {
                let fake = fake.clone();
                tokio::spawn(async move {
                    fake_subscriber(&room, &cache, &backend, &fake, shutdown).await;
                })
            }
            RoomBackend::Live(_) => tokio::spawn(async move {
                live_subscriber(&room, &cache, &backend, shutdown).await;
            }),
            RoomBackend::Disabled => return,
        };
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
    }
}

/// Apply one pub/sub payload: inline state inserts when newer, a
/// revision-only message costs one GET, garbage warns and skips.
async fn apply_payload(room: &str, cache: &RoomCache, backend: &RoomBackend, payload: &str) {
    let Some((envelope_rev, inline)) = decode_state_message(payload) else {
        tracing::warn!("ignoring malformed room state message");
        return;
    };
    if let Some(state) = inline {
        if state.revision != envelope_rev {
            tracing::warn!("room state envelope revision mismatch");
        }
        cache.insert_newer(state).await;
        return;
    }
    if let Some(state) = backend.load(room).await {
        cache.insert_newer(state).await;
    }
}

/// Fake subscriber: one resync GET on start and on lag, then bus messages.
// SYNC-223: test-only behind `test-helpers` (drives the `Fake` backend).
#[cfg(any(test, feature = "test-helpers"))]
async fn fake_subscriber(
    room: &str,
    cache: &RoomCache,
    backend: &RoomBackend,
    fake: &Arc<tokio::sync::Mutex<FakeStore>>,
    mut shutdown: watch::Receiver<bool>,
) {
    let channel = keys::room_state(room);
    let mut rx = fake.lock().await.bus.subscribe();
    if let Some(state) = backend.load(room).await {
        cache.insert_newer(state).await;
    }
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            msg = rx.recv() => match msg {
                Ok((msg_channel, payload)) if msg_channel == channel => {
                    apply_payload(room, cache, backend, &payload).await;
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if let Some(state) = backend.load(room).await {
                        cache.insert_newer(state).await;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
}

/// Live subscriber: one GET resync, then pub/sub until the connection drops,
/// then resync again. Exits on shutdown (dropping `PubSub` unsubscribes).
async fn live_subscriber(
    room: &str,
    cache: &RoomCache,
    backend: &RoomBackend,
    mut shutdown: watch::Receiver<bool>,
) {
    let Some(store) = backend.store().cloned() else {
        return;
    };
    let channel = keys::room_state(room);
    loop {
        if let Some(state) = backend.load(room).await {
            cache.insert_newer(state).await;
        }
        let mut pubsub = match store.state_pubsub().await {
            Ok(pubsub) => pubsub,
            Err(err) => {
                tracing::warn!(%err, "room state pubsub connect failed");
                if shutdown_sleep(&mut shutdown).await {
                    return;
                }
                continue;
            }
        };
        if let Err(err) = pubsub.subscribe(channel.as_str()).await {
            tracing::warn!(%err, "room state subscribe failed");
            if shutdown_sleep(&mut shutdown).await {
                return;
            }
            continue;
        }
        let mut stream = pubsub.on_message();
        loop {
            tokio::select! {
                _ = shutdown.changed() => return,
                msg = stream.next() => {
                    let Some(msg) = msg else { break };
                    let payload: String = match msg.get_payload() {
                        Ok(payload) => payload,
                        Err(_) => continue,
                    };
                    apply_payload(room, cache, backend, &payload).await;
                }
            }
        }
        if *shutdown.borrow() {
            return;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realtime::state::{OwnerKind, create_room_state};
    use crate::realtime::store::{STATE_PUBLISH_MAX_BYTES, state_publish_payload};

    fn sample(room: &str, revision: u64) -> RoomState {
        let mut state = create_room_state(room, "u1", OwnerKind::User, 1_700_000_000_000);
        state.revision = revision;
        state
    }

    /// State whose JSON exceeds the inline limit (revision-only publish).
    fn big(room: &str, revision: u64) -> RoomState {
        let mut state = sample(room, revision);
        let item = crate::realtime::state::PlaylistItem {
            id: "big".to_owned(),
            extra: HashMap::from([(
                "blob".to_owned(),
                serde_json::Value::String("x".repeat(STATE_PUBLISH_MAX_BYTES)),
            )]),
            ..Default::default()
        };
        state.playlist.push(item);
        assert!(serde_json::to_string(&state).expect("json").len() > STATE_PUBLISH_MAX_BYTES);
        state
    }

    #[test]
    fn payload_carries_state_up_to_64kib_then_revision_only() {
        let (rev, inline) =
            decode_state_message(&state_publish_payload(&sample("r", 7))).expect("decode");
        assert_eq!(rev, 7);
        assert_eq!(inline.expect("inline").revision, 7);
        let (rev, inline) =
            decode_state_message(&state_publish_payload(&big("r", 9))).expect("decode");
        assert_eq!(rev, 9);
        assert!(inline.is_none(), "oversize rooms publish revision only");
        assert!(decode_state_message("not json").is_none());
    }

    #[tokio::test]
    async fn stale_inline_state_is_ignored_without_get() {
        let backend = RoomBackend::fake();
        let cache = RoomCache::default();
        assert!(cache.insert_newer(sample("r", 5)).await);
        apply_payload(
            "r",
            &cache,
            &backend,
            &state_publish_payload(&sample("r", 4)),
        )
        .await;
        assert_eq!(cache.get("r").await.expect("cached").revision, 5);
        assert_eq!(backend.get_calls().await, 0, "inline messages never GET");
    }

    #[tokio::test]
    async fn revision_only_message_costs_one_get() {
        let backend = RoomBackend::fake();
        let RoomBackend::Fake(fake) = backend.clone() else {
            panic!("fake backend")
        };
        fake.lock()
            .await
            .rooms
            .insert("r".to_owned(), sample("r", 6));
        let cache = RoomCache::default();
        assert!(cache.insert_newer(sample("r", 5)).await);
        apply_payload("r", &cache, &backend, r#"{"revision":6,"state":null}"#).await;
        assert_eq!(cache.get("r").await.expect("cached").revision, 6);
        assert_eq!(backend.get_calls().await, 1);
    }

    #[tokio::test]
    async fn respawned_subscriber_does_one_resync_get() {
        let state = WsState::new();
        let RoomBackend::Fake(fake) = state.backend().clone() else {
            panic!("fake backend")
        };
        {
            let mut guard = fake.lock().await;
            guard.rooms.insert("r".to_owned(), sample("r", 1));
            guard.commit_fake_write("r");
        }
        let cache = state.room_cache().clone();
        cache.ensure_subscriber("r", &state);
        for _ in 0..50 {
            if cache.get("r").await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(cache.get("r").await.is_some(), "resync fills the cache");
        assert_eq!(state.backend().get_calls().await, 1);
        cache.evict("r").await;
        cache.ensure_subscriber("r", &state);
        for _ in 0..50 {
            if cache.get("r").await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(cache.get("r").await.is_some());
        assert_eq!(
            state.backend().get_calls().await,
            2,
            "respawn resyncs with one GET"
        );
        cache.evict("r").await;
    }

    /// Live-Valkey pub/sub round trip. Ignored: needs a real Valkey, e.g.
    /// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`.
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_state_pubsub_updates_cache() {
        let store = bakasync_store::test_helpers::connect_test_store()
            .await
            .expect("connect to Valkey");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let room = format!("t112-live-{stamp}");
        let backend = RoomBackend::live(store.clone());
        let state = WsState::new().with_backend(backend);
        let mut saved = sample(&room, 0);
        store.put_room_state(&saved).await.expect("put");
        state.room_cache().ensure_subscriber(&room, &state);
        for _ in 0..50 {
            if state.room_cache().get(&room).await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            state.room_cache().get(&room).await.is_some(),
            "resync fills cache"
        );
        saved.revision = 1;
        saved.structural_revision = 2;
        store.put_room_state(&saved).await.expect("put rev 1");
        let mut seen = None;
        for _ in 0..50 {
            seen = state.room_cache().get(&room).await;
            if seen.as_ref().is_some_and(|s| s.revision == 1) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(seen.expect("cached").structural_revision, 2);
        state.room_cache().evict(&room).await;
        store.del(&keys::room_state(&room)).await.expect("cleanup");
    }
}
