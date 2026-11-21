//! Room-state persistence on top of the Valkey [`Store`].
//!
//! [`Store::get_room_state`] reads `room:{id}:state` (key from
//! [`crate::storage::valkey::keys`]); [`Store::put_room_state`] writes the whole JSON
//! with one `SET` — atomic, no TTL, per `PLAN.md` §4. Concurrent writers must
//! use [`room_state_update`] instead: it fences the read-modify-write with the
//! [`ROOM_STATE_CAS_SCRIPT`] compare-and-set on [`RoomState::revision`],
//! retrying a bounded number of times. Implemented as an inherent
//! `impl Store` block in this module (same crate), so the store's existing
//! API is extended, not changed.

use std::future::Future;

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use thiserror::Error;

use super::ownership::OwnerKindResolver;
use super::state::{OwnerKind, RoomState};
use crate::storage::valkey::{Store, StoreError, keys};

/// Compare-and-set attempts before [`room_state_update`] gives up: the
/// caller maps the exhaustion to the existing transient `internal` nack —
/// no new public error code is introduced for conflicts.
pub const ROOM_STATE_CAS_MAX_ATTEMPTS: usize = 8;

/// Full state rides the pub/sub message only up to this JSON size (SYNC-112);
/// bigger rooms publish the revision alone and subscribers fetch with one GET.
pub const STATE_PUBLISH_MAX_BYTES: usize = 64 * 1024;

/// Encode a room-state pub/sub payload for `room:{id}:state` (SYNC-112):
/// `{"revision": N, "state": {...} | null}`. The state is inline when its
/// JSON fits [`STATE_PUBLISH_MAX_BYTES`], otherwise `null` (revision only).
#[must_use]
pub fn state_publish_payload(state: &RoomState) -> String {
    let json = serde_json::to_string(state).unwrap_or_default();
    if json.len() <= STATE_PUBLISH_MAX_BYTES && !json.is_empty() {
        format!(r#"{{"revision":{},"state":{json}}}"#, state.revision)
    } else {
        format!(r#"{{"revision":{},"state":null}}"#, state.revision)
    }
}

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

/// Atomically stores `room:{id}:state` only when its `revision` still
/// matches: `KEYS[1]` is the room state key, `ARGV[1]` the expected revision,
/// `ARGV[2]` the new JSON (already carrying `expected + 1`). Returns
/// `{1, new}` on match, `{0, current}` on mismatch, `{0, ''}` when absent.
/// Style follows [`super::slugs`]: one atomic Lua step, no WATCH round trip.
const ROOM_STATE_CAS_SCRIPT: &str = r#"
local cur = redis.call('GET', KEYS[1])
if not cur then return {0, ''} end
local ok, curj = pcall(cjson.decode, cur)
if not ok or type(curj) ~= 'table' then return {0, cur} end
local rev = tonumber(curj['revision']) or 0
if rev ~= tonumber(ARGV[1]) then return {0, cur} end
redis.call('SET', KEYS[1], ARGV[2])
return {1, ARGV[2]}
"#;

/// Errors from room-state persistence.
#[derive(Debug, Error)]
pub enum RoomStoreError {
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The stored JSON did not serialize or parse.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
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

impl Store {
    /// Load the persisted room state, or `None` when the room is unknown.
    /// A present-but-corrupt record surfaces [`RoomStoreError::Json`].
    pub async fn get_room_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        let raw: Option<String> = self.get(&keys::room_state(room_id)).await?;
        raw.map(|json| serde_json::from_str(&json).map_err(RoomStoreError::from))
            .transpose()
    }

    /// Persist the whole room state JSON with one `SET` (atomic, no TTL).
    /// Ownership transfers must go through
    /// [`super::ownership::transfer_ownership`] before this call so the
    /// owner fields and their log entry land in the same write. Publishes
    /// the new record on `room:{id}:state` (SYNC-112); a publish failure
    /// warns but never fails the write.
    pub async fn put_room_state(&self, state: &RoomState) -> Result<(), RoomStoreError> {
        let json = serde_json::to_string(state)?;
        self.set(&keys::room_state(&state.id), &json).await?;
        Self::publish_best_effort(self, &state.id, state).await;
        Ok(())
    }

    /// Best-effort room-state publish: warn, never error.
    async fn publish_best_effort(&self, room_id: &str, state: &RoomState) {
        let payload = state_publish_payload(state);
        if let Err(err) = self.publish(&keys::room_state(room_id), &payload).await {
            tracing::warn!(room = %crate::telemetry::redact("roomId", room_id), %err, "room state publish failed");
        }
    }

    /// Compare-and-set the room record: stores `next` only when the stored
    /// `revision` still equals `expected_revision` (one atomic `EVAL`).
    /// [`CasOutcome::Applied`] hands the stored record back; the conflict
    /// arm carries the current record when it parses. Takes `next` by value
    /// so the retry seam needs no borrowed-across-await closures.
    pub async fn cas_room_state(
        &self,
        room_id: &str,
        expected_revision: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        let key = keys::room_state(room_id);
        let json = serde_json::to_string(&next)?;
        let expected = expected_revision.to_string();
        let (applied, current): (i32, String) = self
            .eval(
                ROOM_STATE_CAS_SCRIPT,
                &[key.as_str()],
                &[expected.as_str(), json.as_str()],
            )
            .await?;
        if applied == 1 {
            Self::publish_best_effort(self, room_id, &next).await;
            return Ok(CasOutcome::Applied(next));
        }
        if current.is_empty() {
            return Ok(CasOutcome::Missing);
        }
        Ok(CasOutcome::Conflict(serde_json::from_str(&current).ok()))
    }
}

/// Outcome of [`Store::cas_room_state`].
#[derive(Debug)]
pub enum CasOutcome {
    /// The expected revision matched; carries the stored record back.
    Applied(RoomState),
    /// Another writer won; carries the current record when it parses.
    Conflict(Option<RoomState>),
    /// The key is absent (deleted between the read and the CAS).
    Missing,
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
mod tests {
    use super::super::state::{OwnerKind, create_room_state};
    use super::*;

    #[test]
    fn room_state_key_has_no_ttl_semantics() {
        // put_room_state must use the persistent room key (SET, no TTL).
        assert_eq!(keys::room_state("abc"), "room:abc:state");
        let state = create_room_state("abc", "u1", OwnerKind::User, 1);
        let json = serde_json::to_string(&state).expect("serialize");
        // The persisted record holds no slug (SYNC-186: `slug` is skip).
        assert!(!json.contains("\"roomId\""), "slug leaked");
        assert!(!json.contains("\"slug\""), "slug leaked");
        let back: RoomState = serde_json::from_str(&json).expect("parse");
        assert!(back.slug.is_empty(), "slug must not persist");
        let mut expected = state.clone();
        expected.slug = String::new();
        assert_eq!(back, expected);
    }

    #[test]
    fn decode_state_message_round_trip() {
        let state = create_room_state("abc", "u1", OwnerKind::User, 1);
        let payload = state_publish_payload(&state);
        let (revision, back) = decode_state_message(&payload).expect("decodes");
        assert_eq!(revision, state.revision);
        let back = back.expect("inline state");
        // The pub/sub payload carries the persisted record (no slug).
        assert!(back.slug.is_empty(), "slug must not ride pub/sub");
        assert_eq!(back.id, state.id);
        assert_eq!(back.revision, state.revision);
    }

    #[test]
    fn decode_state_message_null_state_is_revision_only() {
        assert_eq!(
            decode_state_message(r#"{"revision":7,"state":null}"#),
            Some((7, None))
        );
        assert_eq!(decode_state_message(r#"{"revision":7}"#), Some((7, None)));
    }

    #[test]
    fn decode_state_message_malformed_falls_back() {
        // Present-but-corrupt state degrades to a revision-only envelope so
        // the caller does one GET instead of dropping the update. "Corrupt"
        // means valid JSON that is not a RoomState (an object missing its
        // required fields, or a wrong JSON type).
        assert_eq!(
            decode_state_message(r#"{"revision":9,"state":{"bogus":true}}"#),
            Some((9, None))
        );
        // A state of the wrong JSON type is corrupt too, not a hard error.
        assert_eq!(
            decode_state_message(r#"{"revision":9,"state":"oops"}"#),
            Some((9, None))
        );
        assert_eq!(
            decode_state_message(r#"{"revision":9,"state":42}"#),
            Some((9, None))
        );
        // A missing or non-u64 revision carries no envelope at all.
        assert_eq!(decode_state_message(r#"{"state":null}"#), None);
        assert_eq!(
            decode_state_message(r#"{"revision":"9","state":null}"#),
            None
        );
        assert_eq!(
            decode_state_message(r#"{"revision":null,"state":null}"#),
            None
        );
        assert_eq!(
            decode_state_message(r#"{"revision":-1,"state":null}"#),
            None
        );
        assert_eq!(decode_state_message("not json"), None);
        assert_eq!(decode_state_message("null"), None);
        assert_eq!(decode_state_message("[1,2]"), None);
        // Serde structs also accept sequences; a bare array is not an
        // envelope even when its positions look field-shaped.
        assert_eq!(decode_state_message("[7,null]"), None);
        // An envelope that is not valid JSON at all carries nothing.
        assert_eq!(
            decode_state_message(r#"{"revision":9,"state":{not json}}"#),
            None
        );
    }

    /// Live-Valkey round-trip for the room record. Ignored by default;
    /// run with a real Valkey, e.g.:
    /// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_room_state_roundtrip() {
        let url = std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
        let store = Store::connect(&url).await.expect("connect to Valkey");

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let room_id = format!("t05-test-{stamp}");
        let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
        state.generation = 7;

        assert_eq!(store.get_room_state(&room_id).await.expect("get"), None);
        store.put_room_state(&state).await.expect("put");
        assert_eq!(
            store.get_room_state(&room_id).await.expect("get back"),
            Some(state)
        );
        assert_eq!(
            store
                .ttl(&keys::room_state(&room_id))
                .await
                .expect("ttl of room state"),
            None,
            "rooms have no TTL"
        );
        store
            .del(&keys::room_state(&room_id))
            .await
            .expect("cleanup");
    }

    /// Live-Valkey CAS fencing for the room record. Ignored by default; run
    /// with a real Valkey, e.g.:
    /// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_room_state_cas() {
        let url = std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
        let store = Store::connect(&url).await.expect("connect to Valkey");

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let room_id = format!("t05-cas-{stamp}");
        let mut state = create_room_state(&room_id, "u1", OwnerKind::User, 1_700_000_000_000);
        assert!(matches!(
            store
                .cas_room_state(&room_id, 0, state.clone())
                .await
                .expect("cas"),
            CasOutcome::Missing
        ));
        store.put_room_state(&state).await.expect("put");
        // Stale expectation loses and reports the current record.
        let mut stale = state.clone();
        stale.playback.paused = false;
        stale.revision = 1;
        let conflict = store.cas_room_state(&room_id, 9, stale).await.expect("cas");
        assert!(matches!(conflict, CasOutcome::Conflict(Some(_))));
        // Fresh expectation wins.
        state.playback.paused = false;
        state.revision = 1;
        assert!(matches!(
            store.cas_room_state(&room_id, 0, state).await.expect("cas"),
            CasOutcome::Applied(_)
        ));
        let back = store
            .get_room_state(&room_id)
            .await
            .expect("get back")
            .expect("present");
        assert!(!back.playback.paused);
        assert_eq!(back.revision, 1);
        store
            .del(&keys::room_state(&room_id))
            .await
            .expect("cleanup");
    }
}
