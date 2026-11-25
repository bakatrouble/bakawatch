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
    }
}

/// Apply one pub/sub payload: inline state inserts when newer, a
/// revision-only message costs one GET, garbage warns and skips.
async fn apply_payload(room: &str, cache: &RoomCache, backend: &RoomBackend, payload: &str) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use bakawatch_schema::room::OwnerKind;
    use bakawatch_schema::room::create_room_state;
    use bakawatch_store::publish::{STATE_PUBLISH_MAX_BYTES, state_publish_payload};

    fn sample(room: &str, revision: u64) -> RoomState {
        let mut state = create_room_state(room, "u1", OwnerKind::User, 1_700_000_000_000);
        state.revision = revision;
        state
    }

    /// State whose JSON exceeds the inline limit (revision-only publish).
    fn big(room: &str, revision: u64) -> RoomState {
        let mut state = sample(room, revision);
        let item = bakawatch_schema::room::PlaylistItem {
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
        let backend = RoomBackend::new(bakawatch_store::test_helpers::live_store().await);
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
    }

    #[tokio::test]
    async fn revision_only_message_costs_one_get() {
        let backend = RoomBackend::new(bakawatch_store::test_helpers::live_store().await);
        let live = backend.store().live.clone();
        live.put_state(&sample("r", 6)).await.expect("seed");
        let seeded = live.get_state("r").await.expect("read").expect("room");
        let revision = seeded.revision;
        let cache = RoomCache::default();
        let mut older = seeded.clone();
        older.revision = revision.saturating_sub(1);
        assert!(cache.insert_newer(older).await);
        apply_payload(
            "r",
            &cache,
            &backend,
            &format!("{{\"revision\":{revision},\"state\":null}}"),
        )
        .await;
        assert_eq!(cache.get("r").await.expect("cached").revision, revision);
    }

    #[tokio::test]
    async fn respawned_subscriber_resyncs_after_evict() {
        let state = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
        state
            .backend()
            .store()
            .live
            .put_state(&sample("r", 1))
            .await
            .expect("seed");
        let cache = state.room_cache().clone();
        cache.ensure_subscriber("r", &state);
        for _ in 0..50 {
            if cache.get("r").await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(cache.get("r").await.is_some(), "resync fills the cache");
        cache.evict("r").await;
        cache.ensure_subscriber("r", &state);
        for _ in 0..50 {
            if cache.get("r").await.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(cache.get("r").await.is_some());
        cache.evict("r").await;
    }

    /// Live pub/sub round trip through the store's room channel.
    #[tokio::test]
    async fn live_state_pubsub_updates_cache() {
        let store = bakawatch_store::test_helpers::live_store().await;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let room = format!("t112-live-{stamp}");
        let state = RoomHub::new(store.clone());
        let mut saved = sample(&room, 0);
        store.live.put_state(&saved).await.expect("put");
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
        saved.structural_revision = 2;
        store.live.put_state(&saved).await.expect("put rev 1");
        let expected = store
            .live
            .get_state(&room)
            .await
            .expect("read")
            .expect("room")
            .revision;
        let mut seen = None;
        for _ in 0..50 {
            seen = state.room_cache().get(&room).await;
            if seen.as_ref().is_some_and(|s| s.revision == expected) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(seen.expect("cached").structural_revision, 2);
        state.room_cache().evict(&room).await;
    }
}
