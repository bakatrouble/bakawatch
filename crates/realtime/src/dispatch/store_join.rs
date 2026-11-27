//! Store-backed `room:join` flow. Join only: a named room that the live store
//! does not hold is refused with `room_not_found`, and nothing is created.
//! Rooms come from `POST /api/rooms` ([`create_room`](crate::room::lifecycle::admission::create_room)).
//!
//! Same decision order as [`join_core`](super::join_core), against the Valkey
//! [`Store`](bakawatch_store::Store): the anonymous-identity check, the
//! room-password gate, participant insert, and S2C emission. The pure
//! decisions are covered by the `join_core` tests; only the Valkey seams
//! (identity branches, store-error mapping) live here. All store failures
//! fail closed with a `room:error` `internal` event — never a silent
//! anonymous join.

use bakawatch_schema::ws::ServerMessage;
use serde_json::Value;

use super::join::{JoinPayload, JoinReject, check_password};
use super::join_core;
use super::router::error_event;
use crate::config::WsConfig;
use crate::identity::argon::verify_secret_async;
use crate::identity::store_identity;
use crate::room::lifecycle::prune::schedule_owner_prune;
use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_ratelimit::room::{RoomLimits, RoomUser};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::ws::MessageKind;
use bakawatch_store::Store;
use governor::clock::Clock;

/// `room:error` for Valkey failures during join (fail-closed).
fn internal_error() -> ServerMessage {
    error_event("internal", None)
}

/// Join `room_key` if the live store holds it. `Ok(None)` means the room is
/// absent: the caller refuses the join.
async fn join_existing_room(
    store: &Store,
    room_key: &str,
    parsed: &JoinPayload,
    caller: &Caller,
    config: &WsConfig,
    now_ms: i64,
) -> Result<Option<Vec<ServerMessage>>, ()> {
    match store.live.get_state(room_key).await {
        Ok(Some(_)) => Ok(Some(
            join_room(
                store,
                room_key,
                parsed,
                caller,
                config.youtube_iframe_default,
                now_ms,
            )
            .await,
        )),
        Ok(None) => Ok(None),
        Err(_) => Err(()),
    }
}

/// Spend one `room:join` attempt from the caller's `(room, user)` bucket.
/// Runs before any argon2 verify, so a denied attempt costs no hashing.
fn join_attempt_allowed<C: Clock>(limits: &RoomLimits<C>, room: &str, user: &str) -> bool {
    limits
        .check(MessageKind::RoomJoin, &RoomUser::new(room, user))
        .allowed
}

/// Run the full join flow against Valkey.
///
/// Returns exactly one `room:join:rejected` (or `room:error`) on failure, or
/// `room:snapshot` + `session:capabilities` + `room:control` on success. A
/// missing room (or no room id) is `room_not_found` and creates nothing. Each
/// attempt to join a named room spends one `room:join` bucket cell; a denied
/// attempt answers `rate_limited` before any verify runs.
pub async fn handle_join_live<C: Clock>(
    store: &Store,
    payload: &Value,
    account: Option<Caller>,
    limits: &RoomLimits<C>,
    config: &WsConfig,
    now_ms: i64,
) -> Vec<ServerMessage> {
    let Ok(parsed) = JoinPayload::try_from(payload) else {
        return vec![JoinReject::InvalidPayload.rejected_event(None)];
    };
    let requested = parsed
        .room_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let caller = match parsed.resolve_caller(account) {
        Ok(caller) => caller,
        Err(reason) => return vec![reason.rejected_event(requested)],
    };
    let Some(room_key) = requested else {
        return vec![JoinReject::RoomNotFound.rejected_event(None)];
    };
    if !join_attempt_allowed(limits, room_key, caller.user_id()) {
        return vec![JoinReject::RateLimited.rejected_event(Some(room_key))];
    }
    match join_existing_room(store, room_key, &parsed, &caller, config, now_ms).await {
        Ok(Some(events)) => events,
        Ok(None) => vec![JoinReject::RoomNotFound.rejected_event(Some(room_key))],
        Err(()) => vec![internal_error()],
    }
}

/// A room with participants and no connected owner gets a successor once the
/// grace passes; a join into such a room may be the one that can start it.
async fn queue_succession_if_ownerless(store: &Store, state: &RoomState, now_ms: i64) {
    if state.has_connected_owner() {
        return;
    }
    if let Err(err) = schedule_owner_prune(store, &state.room_id, now_ms).await {
        tracing::warn!("owner prune queue failed: {err:?}");
    }
}

/// Verify-or-store the anonymous identity, gate on the room password, add
/// the participant, persist, and build the success events. The decisions
/// come from [`join_core`]; this function only performs the Valkey I/O.
async fn join_room(
    store: &Store,
    room_id: &str,
    payload: &JoinPayload,
    caller: &Caller,
    youtube_iframe_default: bool,
    now_ms: i64,
) -> Vec<ServerMessage> {
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = caller
    {
        match store.live.identity_hash(room_id, user_id).await {
            Ok(Some(hash)) => match verify_secret_async(user_secret, &hash).await {
                Ok(true) => {}
                Ok(false) => {
                    return vec![JoinReject::IdentityMismatch.rejected_event(Some(room_id))];
                }
                Err(_) => return vec![internal_error()],
            },
            Ok(None) => {
                if store_identity(store, room_id, user_id, user_secret)
                    .await
                    .is_err()
                {
                    return vec![internal_error()];
                }
            }
            Err(_) => return vec![internal_error()],
        }
    }
    // The argon2 verify runs off-thread against the record loaded here. The
    // commit below accepts the verdict only while the stored hash still matches.
    let Ok(Some(snapshot)) = store.live.get_state(room_id).await else {
        return vec![internal_error()];
    };
    let Ok(password) = check_password(&snapshot, payload.join_password.as_deref()).await else {
        return vec![internal_error()];
    };
    let updated = room_state_update(store, room_id, |state| {
        // Pure gate, re-validated on every CAS retry.
        join_core::apply_join(state, caller, payload, &password, now_ms)
    })
    .await;
    let (state, role) = match updated {
        Ok(ok) => ok,
        // Gate rejections answer exactly like the async gate did.
        Err(RoomStateUpdateError::Mutate(reason)) => {
            return vec![reason.rejected_event(Some(room_id))];
        }
        // Deleted between the existence check and now (or raced): fail closed
        // rather than joining a phantom room.
        Err(_) => return vec![internal_error()],
    };
    queue_succession_if_ownerless(store, &state, now_ms).await;
    join_core::join_events(&state, room_id, caller, role, youtube_iframe_default)
}
