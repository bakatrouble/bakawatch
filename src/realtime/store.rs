//! Room-state persistence on top of the Valkey [`Store`].
//!
//! [`Store::get_room_state`] reads `room:{id}:state` (key from
//! [`crate::storage::valkey::keys`]); [`Store::put_room_state`] writes the whole JSON
//! with one `SET` — atomic, no TTL, per `PLAN.md` §4. The inherent
//! `impl Store` block (plus [`RoomStoreError`] and [`CasOutcome`]) lives in
//! the `bakasync-store` crate (SYNC-205 step 4) and is re-exported here;
//! this module keeps the CAS retry seam, the pub/sub decoder, and the
//! `SaveRoomState` trait. Concurrent writers must use
//! [`room_state_update`] instead: it fences the read-modify-write with the
//! compare-and-set on [`RoomState::revision`],
//! retrying a bounded number of times.

use std::future::Future;

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use thiserror::Error;

use super::ownership::OwnerKindResolver;
use super::state::{OwnerKind, RoomState};
use crate::storage::valkey::{Store, StoreError};

#[cfg(test)]
use crate::storage::valkey::keys;

pub use bakasync_store::room_state::{CasOutcome, RoomStoreError};

/// Compare-and-set attempts before [`room_state_update`] gives up: the
/// caller maps the exhaustion to the existing transient `internal` nack —
/// no new public error code is introduced for conflicts.
pub const ROOM_STATE_CAS_MAX_ATTEMPTS: usize = 8;

/// Encode a room-state pub/sub payload for `room:{id}:state` (SYNC-112):
/// `{"revision": N, "state": {...} | null}`. The state is inline when its
/// JSON fits [`STATE_PUBLISH_MAX_BYTES`], otherwise `null` (revision only).
pub use bakasync_domain::state::{STATE_PUBLISH_MAX_BYTES, state_publish_payload};

/// Typed `room:{id}:state` pub/sub envelope (SYNC-112):
/// `{"revision": N, "state": {...} | null}`. The `state` field is lenient:
/// a present-but-corrupt object decodes to `None` so the caller degrades
/// to one `GET`, exactly like the previous field-by-field read.
#[derive(Debug, Deserialize)]
struct StatePublishEnvelope {
    revision: u64,
    #[serde(default, deserialize_with = "deserialize_lenient_room_state")]
    state: Option<RoomState>,
}

/// `state` that tolerates corrupt payloads: `null`/missing is `None`, a
/// valid [`RoomState`] is `Some`, and anything else (wrong type, corrupt
/// object) is `None` instead of failing the whole envelope.
fn deserialize_lenient_room_state<'de, D>(deserializer: D) -> Result<Option<RoomState>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<Value>::deserialize(deserializer)?;
    Ok(raw.and_then(|v| serde_json::from_value(v).ok()))
}

/// Decode a room-state pub/sub payload: the envelope revision plus the inline
/// state when present. A present-but-corrupt state decodes to `None` (the
/// caller then does one GET), so a bad publish degrades to a fetch.
#[must_use]
pub fn decode_state_message(payload: &str) -> Option<(u64, Option<RoomState>)> {
    let value: Value = serde_json::from_str(payload).ok()?;
    // The envelope is an object; serde structs also accept sequences, so
    // reject non-objects up front to keep the previous fallback (a bare
    // array or scalar carries no envelope at all).
    if !value.is_object() {
        return None;
    }
    let envelope: StatePublishEnvelope = serde_json::from_value(value).ok()?;
    Some((envelope.revision, envelope.state))
}

/// Store seam for `PATCH /api/rooms/{id}/settings`: persist one mutated
/// room record. Implemented for [`Store`]; tests use the in-process test
/// backend.
pub trait SaveRoomState: Sync {
    /// Backend error; any error fails the request (never silent).
    type Error: std::fmt::Debug + Send;
    /// Persist the whole room state JSON with one `SET` (atomic, no TTL).
    fn save_room_state(
        &self,
        state: &RoomState,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

impl SaveRoomState for Store {
    type Error = RoomStoreError;

    async fn save_room_state(&self, state: &RoomState) -> Result<(), Self::Error> {
        self.put_room_state(state).await
    }
}

/// Errors from [`room_state_update`]. Conflict exhaustion maps to the
/// existing transient `internal` nack at every call site — no new public
/// error code is introduced.
#[derive(Debug, Error)]
pub enum RoomStateUpdateError<E> {
    /// The room is gone (absent on load, or deleted before the CAS landed).
    #[error("room not found")]
    NotFound,
    /// Every attempt lost the CAS race ([`ROOM_STATE_CAS_MAX_ATTEMPTS`]).
    #[error("room state write conflict")]
    Conflict,
    /// The underlying Valkey command failed, or the stored JSON did not
    /// serialize or parse.
    #[error(transparent)]
    Store(#[from] RoomStoreError),
    /// The mutation itself refused the write (validation, gate); the caller
    /// maps `E` to its existing nack and no retry happens.
    #[error("room state mutation refused the write")]
    Mutate(E),
}

/// Read-modify-CAS loop behind a fake-friendly seam: `load` reads the room
/// (or `None`), `cas` stores only on a revision match, `mutate` transforms a
/// clone. Each attempt stamps `revision = expected + 1` after `mutate`
/// succeeds, so a concurrent writer's bump fails this attempt's CAS and the
/// next attempt replays `mutate` on the winner's record — no update is lost.
/// Mutation refusals (`Err`) return immediately without consuming attempts.
pub async fn room_state_update_with<T, E, L, C, M, LoadFut, CasFut>(
    mut load: L,
    mut cas: C,
    mut mutate: M,
) -> Result<(RoomState, T), RoomStateUpdateError<E>>
where
    L: FnMut() -> LoadFut,
    LoadFut: Future<Output = Result<Option<RoomState>, RoomStoreError>>,
    C: FnMut(u64, RoomState) -> CasFut,
    CasFut: Future<Output = Result<CasOutcome, RoomStoreError>>,
    M: FnMut(&mut RoomState) -> Result<T, E>,
{
    let cas_span = tracing::info_span!("room.cas", attempts = tracing::field::Empty);
    let _cas_guard = cas_span.enter();
    let mut conflicts = 0;
    loop {
        let current = load().await?.ok_or(RoomStateUpdateError::NotFound)?;
        let expected = current.revision;
        let mut next = current;
        let out = mutate(&mut next).map_err(RoomStateUpdateError::Mutate)?;
        next.revision = expected.saturating_add(1);
        match cas(expected, next).await? {
            CasOutcome::Applied(saved) => return Ok((saved, out)),
            CasOutcome::Missing => return Err(RoomStateUpdateError::NotFound),
            CasOutcome::Conflict(_) => {
                conflicts += 1;
                cas_span.record("attempts", conflicts);
                tracing::debug!(attempt = conflicts, "room cas conflict, retrying");
                if conflicts >= ROOM_STATE_CAS_MAX_ATTEMPTS {
                    tracing::warn!(attempts = conflicts, "room cas retries exhausted");
                    return Err(RoomStateUpdateError::Conflict);
                }
            }
        }
    }
}

/// Fenced room-state write against the live store: loads `room:{id}:state`,
/// applies `mutate` to a clone, and CAS-commits with
/// [`Store::cas_room_state`], retrying lost races up to
/// [`ROOM_STATE_CAS_MAX_ATTEMPTS`] times. Returns the stored record plus the
/// mutation's value. Round trips without contention: one `GET` + one `EVAL`.
pub async fn room_state_update<T, E>(
    store: &Store,
    room_id: &str,
    mutate: impl FnMut(&mut RoomState) -> Result<T, E>,
) -> Result<(RoomState, T), RoomStateUpdateError<E>> {
    room_state_update_with(
        || store.get_room_state(room_id),
        |expected, next: RoomState| store.cas_room_state(room_id, expected, next),
        mutate,
    )
    .await
}

/// [`OwnerKindResolver`] over the accounts schema: an identity with a
/// `user:{uid}` row resolves to [`OwnerKind::User`], otherwise
/// [`OwnerKind::Anonymous`].
pub struct StoreOwnerKindResolver<'a> {
    store: &'a Store,
}

impl<'a> StoreOwnerKindResolver<'a> {
    /// Borrow a store for account lookups.
    #[must_use]
    pub fn new(store: &'a Store) -> Self {
        Self { store }
    }
}

impl OwnerKindResolver for StoreOwnerKindResolver<'_> {
    type Error = StoreError;

    async fn resolve_owner_kind(&self, user_id: &str) -> Result<OwnerKind, Self::Error> {
        Ok(if self.store.account_exists(user_id).await? {
            OwnerKind::User
        } else {
            OwnerKind::Anonymous
        })
    }
}
#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
