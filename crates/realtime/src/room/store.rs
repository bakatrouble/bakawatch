//! Room-state persistence helpers on top of
//! [`LiveRoomsRepo`](bakawatch_store::repos::LiveRoomsRepo).
//!
//! [`LiveRoomsRepo::get_state`] reads the merged room record and
//! [`LiveRoomsRepo::put_state`] writes it. Concurrent writers must use
//! [`room_state_update`] instead: it runs the read-modify-write under the
//! room's commit lock ([`LiveRoomsRepo::update_locked`]), retrying only lost
//! locks a bounded number of times. This module keeps that loop and the
//! pub/sub decoder.

use std::future::Future;

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use thiserror::Error;

use crate::room::ownership::OwnerKindResolver;
use bakawatch_schema::room::{OwnerKind, RoomState};
use bakawatch_store::Store;
use bakawatch_store::repos::live::{CasOutcome, LockedUpdate, RoomStoreError};

/// Compare-and-set attempts before [`room_state_update`] gives up: the
/// caller maps the exhaustion to the existing transient `internal` nack —
/// no new public error code is introduced for conflicts.
pub const ROOM_STATE_CAS_MAX_ATTEMPTS: usize = 8;

/// Encode a room-state pub/sub payload for `room:{id}:state`:
/// `{"revision": N, "state": {...} | null}`. The state is inline when its
/// JSON fits [`STATE_PUBLISH_MAX_BYTES`], otherwise `null` (revision only).
/// Typed `room:{id}:state` pub/sub envelope:
/// `{"revision": N, "state": {...} | null}`. The `state` field is lenient:
/// a present-but-corrupt object decodes to `None` so the caller degrades
/// to one `GET`.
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
    /// No room backend is available (startup without Valkey): fails closed.
    #[error("room backend unavailable")]
    Unavailable,
}

/// Read-modify-CAS loop behind a fake-friendly seam: `load` reads the room
/// (or `None`), `cas` stores only on a revision match, `mutate` transforms a
/// clone. Each attempt stamps `revision = expected + 1` after `mutate`
/// succeeds, so a concurrent writer's bump fails this attempt's CAS and the
/// next attempt replays `mutate` on the winner's record — no update is lost.
/// Mutation refusals (`Err`) return immediately without consuming attempts.
/// A mutation that leaves the record equal to what was loaded skips the CAS
/// entirely: no revision bump and no publish.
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
    let mut conflicts = ConflictCount::new(cas_span.clone());
    loop {
        let current = load().await?.ok_or(RoomStateUpdateError::NotFound)?;
        let expected = current.revision;
        let mut next = current.clone();
        let out = mutate(&mut next).map_err(RoomStateUpdateError::Mutate)?;
        if next == current {
            // A true no-op: nothing to store, so no CAS, no revision bump, no
            // publish. The stored record is the one just loaded.
            return Ok((current, out));
        }
        next.revision = expected.saturating_add(1);
        match cas(expected, next).await? {
            CasOutcome::Applied(saved) => return Ok((saved, out)),
            CasOutcome::Missing => return Err(RoomStateUpdateError::NotFound),
            CasOutcome::Conflict(_) => conflicts.record::<E>()?,
        }
    }
}

/// Counts lost CAS races for the retry loop's log and exhaustion check.
struct ConflictCount {
    span: tracing::Span,
    conflicts: usize,
}

impl ConflictCount {
    /// Counter for the span opened by [`room_state_update_with`].
    fn new(span: tracing::Span) -> Self {
        Self { span, conflicts: 0 }
    }

    /// Account for one lost race: `Err(Conflict)` once the attempt budget is
    /// spent, `Ok(())` to retry.
    fn record<E>(&mut self) -> Result<(), RoomStateUpdateError<E>> {
        self.conflicts += 1;
        self.span.record("attempts", self.conflicts);
        tracing::debug!(attempt = self.conflicts, "room cas conflict, retrying");
        if self.conflicts >= ROOM_STATE_CAS_MAX_ATTEMPTS {
            return Err(retries_exhausted(self.conflicts));
        }
        Ok(())
    }
}

/// Log the spent CAS budget and name the error it maps to.
fn retries_exhausted<E>(attempts: usize) -> RoomStateUpdateError<E> {
    tracing::warn!(attempts, "room cas retries exhausted");
    RoomStateUpdateError::Conflict
}

/// Fenced room-state write against the live store: the read-modify-write runs
/// under the room's commit lock ([`bakawatch_store::LiveRoomsRepo::update_locked`]),
/// so a busy room makes the caller wait rather than lose a race. Returns the
/// stored record plus the mutation's value. Only a lost lock (a holder that
/// outlived its lock) or a busy wait counts against
/// [`ROOM_STATE_CAS_MAX_ATTEMPTS`]; a refused mutation and a commit error are
/// returned at once, never replayed.
pub async fn room_state_update<T, E>(
    store: &Store,
    room_id: &str,
    mut mutate: impl FnMut(&mut RoomState) -> Result<T, E>,
) -> Result<(RoomState, T), RoomStateUpdateError<E>> {
    let cas_span = tracing::info_span!("room.cas", attempts = tracing::field::Empty);
    let _cas_guard = cas_span.enter();
    let mut conflicts = ConflictCount::new(cas_span.clone());
    loop {
        match store.live.update_locked(room_id, &mut mutate).await? {
            LockedUpdate::Applied(saved, value) => return Ok((*saved, value)),
            LockedUpdate::NotFound => return Err(RoomStateUpdateError::NotFound),
            LockedUpdate::Refused(err) => return Err(RoomStateUpdateError::Mutate(err)),
            LockedUpdate::Conflict | LockedUpdate::Busy => conflicts.record::<E>()?,
        }
    }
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
    type Error = bakawatch_store::sql::SqlStoreError;

    async fn resolve_owner_kind(&self, user_id: &str) -> Result<OwnerKind, Self::Error> {
        Ok(
            if self.store.accounts.find_by_uid(user_id).await?.is_some() {
                OwnerKind::User
            } else {
                OwnerKind::Anonymous
            },
        )
    }
}
