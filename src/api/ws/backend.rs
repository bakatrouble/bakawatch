//! Room backend: Valkey for production, in-memory for tests (T09).
//!
//! The transport joins through this enum so integration tests can run the
//! real socket loop without Valkey: [`RoomBackend::Fake`] mirrors the
//! production flow on [`FakeStore`](crate::realtime::dispatch::FakeStore).
//! [`RoomBackend::Disabled`] fails joins closed when the server started
//! without a store (auth routes are unmounted in that case too).

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::Mutex;

use crate::config::ServeConfig;
use crate::realtime::admission::Caller;
use crate::realtime::dispatch::{FakeStore, handle_join_fake, store_join};
use crate::realtime::state::RoomState;
use crate::storage::sql::SqlStore;
use crate::storage::valkey::Store;

/// Where room joins read and write.
#[derive(Clone, Debug)]
pub enum RoomBackend {
    /// In-memory rooms for tests (no network).
    Fake(Arc<Mutex<FakeStore>>),
    /// Valkey-backed rooms (production).
    Live(Store),
    /// No store available: every join fails closed.
    Disabled,
}

impl RoomBackend {
    /// In-memory backend for tests.
    #[must_use]
    pub fn fake() -> Self {
        Self::Fake(Arc::new(Mutex::new(FakeStore::default())))
    }

    /// Valkey-backed backend (production).
    #[must_use]
    pub fn live(store: Store) -> Self {
        Self::Live(store)
    }

    /// Fail-closed backend for servers started without Valkey.
    #[must_use]
    pub fn disabled() -> Self {
        Self::Disabled
    }

    /// The Valkey store, if this backend has one.
    #[must_use]
    pub fn store(&self) -> Option<&Store> {
        match self {
            Self::Live(store) => Some(store),
            Self::Fake(_) | Self::Disabled => None,
        }
    }

    /// Run the join flow and return the S2C events to answer with. The SQL
    /// registry (SYNC-164) registers fresh claims; `None` (tests) skips it.
    pub async fn handle_join(
        &self,
        payload: &Value,
        account: Option<Caller>,
        config: &ServeConfig,
        now_ms: i64,
        registry: Option<&SqlStore>,
    ) -> Vec<Value> {
        match self {
            Self::Fake(fake) => {
                let mut guard = fake.lock().await;
                handle_join_fake(&mut guard, payload, account, config, now_ms)
            }
            Self::Live(store) => {
                store_join::handle_join_live(store, registry, payload, account, config, now_ms)
                    .await
            }
            Self::Disabled => vec![crate::realtime::dispatch::router::error_event(
                "internal", None,
            )],
        }
    }

    /// Load one room's state, or `None` when unknown (or disabled).
    /// Store errors map to `None`: the ticker skips the tick.
    /// The fake arm counts calls (Valkey `GET` analogue for cache tests).
    pub async fn load(&self, room_id: &str) -> Option<RoomState> {
        match self {
            Self::Fake(fake) => fake.lock().await.counted_load(room_id),
            Self::Live(store) => store.get_room_state(room_id).await.ok().flatten(),
            Self::Disabled => None,
        }
    }

    /// Fake `GET` calls since creation (0 for live/disabled). Cache tests
    /// assert this stays flat during steady state.
    pub async fn get_calls(&self) -> u64 {
        match self {
            Self::Fake(fake) => fake.lock().await.get_calls,
            Self::Live(_) | Self::Disabled => 0,
        }
    }

    /// Mark `room_id` empty as of `now_ms` (SYNC-160 leave path): the caller
    /// (socket disconnect) already verified no member is left. Fake mutates
    /// in place; Live persists through the fenced write, best-effort
    /// (a deleted room simply misses); Disabled is a no-op. Joins clear the
    /// stamp through [`add_participant`](crate::realtime::add_participant).
    pub async fn note_room_quiet(&self, room_id: &str, now_ms: i64) {
        match self {
            Self::Fake(fake) => {
                let mut guard = fake.lock().await;
                if guard.rooms.contains_key(room_id) {
                    if let Some(state) = guard.rooms.get_mut(room_id) {
                        state.empty_since_ms = Some(now_ms);
                    }
                    guard.commit_fake_write(room_id);
                }
            }
            Self::Live(store) => {
                let _ = crate::realtime::store::room_state_update(store, room_id, |state| {
                    state.empty_since_ms = Some(now_ms);
                    Ok::<(), std::convert::Infallible>(())
                })
                .await;
            }
            Self::Disabled => {}
        }
    }
}

impl Default for RoomBackend {
    fn default() -> Self {
        Self::fake()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realtime::state::{OwnerKind, create_room_state};

    #[tokio::test]
    async fn fake_note_room_quiet_stamps_empty_age() {
        let backend = RoomBackend::fake();
        let RoomBackend::Fake(fake) = backend.clone() else {
            panic!("fake backend")
        };
        {
            let mut guard = fake.lock().await;
            let mut state = create_room_state("room-1", "u1", OwnerKind::User, 1000);
            state.empty_since_ms = None;
            guard.rooms.insert("room-1".to_owned(), state);
        }
        backend.note_room_quiet("room-1", 2000).await;
        assert_eq!(
            fake.lock()
                .await
                .rooms
                .get("room-1")
                .expect("room")
                .empty_since_ms,
            Some(2000)
        );
        // Unknown rooms are ignored.
        backend.note_room_quiet("missing", 3000).await;
    }

    #[tokio::test]
    async fn disabled_note_room_quiet_is_noop() {
        RoomBackend::disabled()
            .note_room_quiet("room-1", 2000)
            .await;
    }
}
