//! Room backend: Valkey for production, in-memory for tests (T09).
//!
//! The transport joins through this enum so integration tests can run the
//! real socket loop without Valkey: [`RoomBackend::Fake`] mirrors the
//! production flow on [`FakeStore`](crate::dispatch::FakeStore).
//! [`RoomBackend::Disabled`] fails joins closed when the server started
//! without a store (auth routes are unmounted in that case too).

// `Arc`/`Mutex` only wrap the test-only `FakeStore`.
#[cfg(any(test, feature = "test-helpers"))]
use std::sync::Arc;

use serde_json::Value;
#[cfg(any(test, feature = "test-helpers"))]
use tokio::sync::Mutex;

use crate::config::WsConfig;
use bakasync_domain::caller::Caller;
// `FakeStore`/`handle_join_fake` are test-only behind
// `test-helpers`; `store_join` is the production path.
use crate::dispatch::store_join;
#[cfg(any(test, feature = "test-helpers"))]
use crate::dispatch::{FakeStore, handle_join_fake};
use crate::store::{RoomStateUpdateError, room_state_update};
use bakasync_domain::state::RoomState;
use bakasync_store::sql::SqlStore;
use bakasync_store::valkey::Store;

/// Where room joins read and write.
#[derive(Clone, Debug)]
pub enum RoomBackend {
    /// In-memory rooms for tests (no network). Behind `test-helpers`
    /// so release builds never contain the fake.
    #[cfg(any(test, feature = "test-helpers"))]
    Fake(Arc<Mutex<FakeStore>>),
    /// Valkey-backed rooms (production).
    Live(Store),
    /// No store available: every join fails closed.
    Disabled,
}

impl RoomBackend {
    /// In-memory backend for tests. Behind `test-helpers`.
    #[cfg(any(test, feature = "test-helpers"))]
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
            #[cfg(any(test, feature = "test-helpers"))]
            Self::Fake(_) => None,
            Self::Disabled => None,
        }
    }

    /// Run the join flow and return the S2C events to answer with. The SQL
    /// registry registers fresh claims; `None` (tests) skips it.
    pub async fn handle_join(
        &self,
        payload: &Value,
        account: Option<Caller>,
        config: &WsConfig,
        now_ms: i64,
        registry: Option<&SqlStore>,
    ) -> Vec<Value> {
        match self {
            #[cfg(any(test, feature = "test-helpers"))]
            Self::Fake(fake) => {
                let mut guard = fake.lock().await;
                handle_join_fake(&mut guard, payload, account, config, now_ms)
            }
            Self::Live(store) => {
                store_join::handle_join_live(store, registry, payload, account, config, now_ms)
                    .await
            }
            Self::Disabled => vec![crate::dispatch::router::error_event("internal", None)],
        }
    }

    /// Load one room's state, or `None` when unknown (or disabled).
    /// Store errors map to `None`: the ticker skips the tick.
    /// The fake arm counts calls (Valkey `GET` analogue for cache tests).
    pub async fn load(&self, room_id: &str) -> Option<RoomState> {
        match self {
            #[cfg(any(test, feature = "test-helpers"))]
            Self::Fake(fake) => fake.lock().await.counted_load(room_id),
            Self::Live(store) => store.get_room_state(room_id).await.ok().flatten(),
            Self::Disabled => None,
        }
    }

    /// Fake `GET` calls since creation (0 for live/disabled). Cache tests
    /// assert this stays flat during steady state. Test-only behind
    /// `test-helpers`: only the `Fake` arm reads the counter.
    #[cfg(any(test, feature = "test-helpers"))]
    pub async fn get_calls(&self) -> u64 {
        match self {
            #[cfg(any(test, feature = "test-helpers"))]
            Self::Fake(fake) => fake.lock().await.get_calls,
            Self::Live(_) | Self::Disabled => 0,
        }
    }

    /// Mark `room_id` empty as of `now_ms`: the caller
    /// (socket disconnect) already verified no member is left. Fake mutates
    /// in place; Live persists through the fenced write, best-effort
    /// (a deleted room simply misses); Disabled is a no-op. Joins clear the
    /// stamp through [`add_participant`](bakasync_domain::state::add_participant).
    pub async fn note_room_quiet(&self, room_id: &str, now_ms: i64) {
        match self {
            #[cfg(any(test, feature = "test-helpers"))]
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
                let _ = crate::store::room_state_update(store, room_id, |state| {
                    state.empty_since_ms = Some(now_ms);
                    Ok::<(), std::convert::Infallible>(())
                })
                .await;
            }
            Self::Disabled => {}
        }
    }
}

// The default backend is the fail-closed one when the fake is
// compiled out; `main` always overrides it via `with_backend`, and tests
// override it with `with_backend(RoomBackend::fake())`.
#[cfg(any(test, feature = "test-helpers"))]
impl Default for RoomBackend {
    fn default() -> Self {
        Self::fake()
    }
}

/// Failure of a plain room read through [`RoomBackend::load_room`].
#[derive(Debug, thiserror::Error)]
pub enum RoomLoadError {
    /// No room backend is available (startup without Valkey).
    #[error("room backend unavailable")]
    Unavailable,
    /// The store read failed.
    #[error(transparent)]
    Store(#[from] bakasync_store::room_state::RoomStoreError),
}

impl RoomBackend {
    /// Read one room: `None` when absent. Disabled fails closed.
    ///
    /// # Errors
    /// [`RoomLoadError::Unavailable`] when disabled, otherwise the store error.
    pub async fn load_room(&self, room_id: &str) -> Result<Option<RoomState>, RoomLoadError> {
        match self {
            #[cfg(any(test, feature = "test-helpers"))]
            Self::Fake(fake) => Ok(fake.lock().await.rooms.get(room_id).cloned()),
            Self::Live(store) => Ok(store.get_room_state(room_id).await?),
            Self::Disabled => Err(RoomLoadError::Unavailable),
        }
    }

    /// Read-modify-write one room. `mutate` runs on a copy; `Err` leaves the
    /// room untouched. On success the stored state (revision bumped) comes
    /// back with the mutation's value, and subscribers see the publish.
    ///
    /// Live goes through the CAS loop; Fake applies the same steps under one
    /// lock. Disabled fails closed with [`RoomStateUpdateError::Unavailable`].
    ///
    /// # Errors
    /// The [`RoomStateUpdateError`] variants: not found, refused by `mutate`,
    /// CAS conflict, store failure, or unavailable backend.
    pub async fn update_room<T, E>(
        &self,
        room_id: &str,
        mutate: impl FnMut(&mut RoomState) -> Result<T, E>,
    ) -> Result<(RoomState, T), RoomStateUpdateError<E>> {
        match self {
            #[cfg(any(test, feature = "test-helpers"))]
            Self::Fake(fake) => fake_update_room(fake, room_id, mutate).await,
            Self::Live(store) => room_state_update(store, room_id, mutate).await,
            Self::Disabled => Err(RoomStateUpdateError::Unavailable),
        }
    }
}

/// In-memory [`RoomBackend::update_room`]: one lock covers the read, the
/// mutation, the write, and the publish (`commit_fake_write`).
#[cfg(any(test, feature = "test-helpers"))]
async fn fake_update_room<T, E>(
    fake: &Arc<Mutex<FakeStore>>,
    room_id: &str,
    mut mutate: impl FnMut(&mut RoomState) -> Result<T, E>,
) -> Result<(RoomState, T), RoomStateUpdateError<E>> {
    let mut guard = fake.lock().await;
    let mut next = guard
        .rooms
        .get(room_id)
        .cloned()
        .ok_or(RoomStateUpdateError::NotFound)?;
    let out = mutate(&mut next).map_err(RoomStateUpdateError::Mutate)?;
    guard.rooms.insert(room_id.to_owned(), next);
    guard.commit_fake_write(room_id);
    let saved = guard
        .rooms
        .get(room_id)
        .cloned()
        .ok_or(RoomStateUpdateError::NotFound)?;
    Ok((saved, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakasync_domain::state::{OwnerKind, create_room_state};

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
