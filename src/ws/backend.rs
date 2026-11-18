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
use crate::store::Store;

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

    /// Run the join flow and return the S2C events to answer with.
    pub async fn handle_join(
        &self,
        payload: &Value,
        account: Option<Caller>,
        config: &ServeConfig,
        now_ms: i64,
    ) -> Vec<Value> {
        match self {
            Self::Fake(fake) => {
                let mut guard = fake.lock().await;
                handle_join_fake(&mut guard, payload, account, config, now_ms)
            }
            Self::Live(store) => {
                store_join::handle_join_live(store, payload, account, config, now_ms).await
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
}

impl Default for RoomBackend {
    fn default() -> Self {
        Self::fake()
    }
}
