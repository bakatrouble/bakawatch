//! Room backend: the live room record through the store's repos.
//!
//! The transport joins and reads rooms through [`RoomBackend`]. A store
//! failure fails the operation closed; there is no in-memory stand-in.

use bakawatch_schema::instant::from_unix_millis;
use serde_json::Value;

use crate::config::WsConfig;
use crate::dispatch::store_join;
use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_ratelimit::room::RoomLimits;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::Store;

/// Where room joins and room state read and write: the live store.
#[derive(Clone, Debug)]
pub struct RoomBackend {
    store: Store,
}

/// Failure of a plain room read through [`RoomBackend::load_room`].
#[derive(Debug, thiserror::Error)]
pub enum RoomLoadError {
    /// The store read failed.
    #[error(transparent)]
    Store(#[from] bakawatch_store::repos::live::RoomStoreError),
}

impl RoomBackend {
    /// Backend over the connected store.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// The store this backend reads and writes.
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Run the join flow and return the S2C events to answer with. Fresh
    /// claims register the room in the SQL registry.
    pub async fn handle_join(
        &self,
        payload: &Value,
        account: Option<Caller>,
        limits: &RoomLimits,
        config: &WsConfig,
        now_ms: i64,
    ) -> Vec<ServerMessage> {
        store_join::handle_join_live(&self.store, payload, account, limits, config, now_ms).await
    }

    /// Load one room's state, or `None` when unknown. Store errors map to
    /// `None`: the ticker skips the tick.
    pub async fn load(&self, room_id: &str) -> Option<RoomState> {
        self.store.live.get_state(room_id).await.ok().flatten()
    }

    /// Mark `room_id` empty as of `now_ms`: the caller (socket disconnect)
    /// already verified no member is left. Persists through the fenced
    /// write, best-effort (a deleted room simply misses). Joins clear the
    /// stamp through [`add_participant`](bakawatch_schema::room::rules::state::add_participant).
    pub async fn note_room_quiet(&self, room_id: &str, now_ms: i64) {
        let _ = room_state_update(&self.store, room_id, |state| {
            state.empty_since = Some(from_unix_millis(now_ms));
            Ok::<(), std::convert::Infallible>(())
        })
        .await;
    }

    /// Read one room: `None` when absent.
    ///
    /// # Errors
    /// [`RoomLoadError::Store`] when the store read fails.
    pub async fn load_room(&self, room_id: &str) -> Result<Option<RoomState>, RoomLoadError> {
        Ok(self.store.live.get_state(room_id).await?)
    }

    /// Read-modify-write one room. `mutate` runs on a copy; `Err` leaves the
    /// room untouched. On success the stored state (revision bumped) comes
    /// back with the mutation's value, and subscribers see the publish.
    ///
    /// # Errors
    /// The [`RoomStateUpdateError`] variants: not found, refused by `mutate`,
    /// CAS conflict, or store failure.
    pub async fn update_room<T, E>(
        &self,
        room_id: &str,
        mutate: impl FnMut(&mut RoomState) -> Result<T, E>,
    ) -> Result<(RoomState, T), RoomStateUpdateError<E>> {
        room_state_update(&self.store, room_id, mutate).await
    }
}
