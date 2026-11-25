//! Store-backed `room:join` flow.
//!
//! Same decision order as [`super::flow::handle_join_fake`], but against the
//! Valkey [`Store`](bakawatch_store::Store): admission
//! ([`create_room`](super::admission::create_room) claims the slug
//! atomically), the anonymous-identity check, the room-password gate,
//! participant insert, and S2C emission. Fake-store behavior is covered by
//! the `flow` tests; only the Valkey seams (identity branches, store-error
//! mapping) are new here. All store failures fail closed with a `room:error`
//! `internal` event — never a silent anonymous join.

use serde_json::Value;

use super::join::{JoinPayload, JoinReject, parse_join_payload, rejected_event, resolve_caller};
use super::join_core;
use super::router::error_event;
use crate::config::WsConfig;
use crate::identity::argon::verify_secret_async;
use crate::identity::store_identity;
use crate::room::lifecycle::admission::{AdmissionError, RoomCreated, create_room};
use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_schema::room::caller::Caller;
use bakawatch_store::RoomRegistration;
use bakawatch_store::Store;

/// `room:error` for Valkey failures during join (fail-closed).
fn internal_error() -> Value {
    error_event("internal", None)
}

/// Why the creation path did not produce a room to join.
enum ClaimFailure {
    /// Admission refused the request; the wire reason is reported.
    Rejected(JoinReject),
    /// A store or registry failure (fail-closed).
    Internal,
}

/// Join `room_key` if the live store already holds it. `Ok(None)` means the
/// room is absent and the caller must create it.
async fn join_existing_room(
    store: &Store,
    room_key: &str,
    parsed: &JoinPayload,
    caller: &Caller,
    config: &WsConfig,
    now_ms: i64,
) -> Result<Option<Vec<Value>>, ()> {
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

/// Register a fresh claim in the SQL registry from its creation-time state.
/// A lost claim race (`created: false`) leaves the winner's row alone.
async fn register_created_room(store: &Store, created: &RoomCreated) -> Result<(), ()> {
    if !created.created {
        return Ok(());
    }
    let reg = RoomRegistration {
        slug: &created.slug,
        owner_id: &created.state.owner_id,
        owner_kind: created.state.owner_kind,
        permanent: created.state.permanent,
        display_name: created.state.display_name.as_deref(),
        now_ms: created.state.owner_updated_at,
    };
    match store.rooms.register_room(reg).await {
        Ok(_) => Ok(()),
        Err(_) => Err(()),
    }
}

/// Log one admission outcome: outcome, redacted slug, and admission version.
fn log_admission(created: &RoomCreated) {
    tracing::debug!(
        outcome = if created.created { "created" } else { "joined" },
        room = %bakawatch_telemetry::redact::redact("roomId", &created.slug),
        admission_version = created.state.room_security.admission_version,
        "room admission"
    );
}

/// Claim the requested room (or join the claim-race winner) and register a
/// fresh claim. Logs the admission outcome exactly once.
async fn claim_room(
    store: &Store,
    caller: &Caller,
    requested: Option<&str>,
    config: &WsConfig,
) -> Result<RoomCreated, ClaimFailure> {
    let created = match create_room(store, caller, requested, config).await {
        Ok(created) => created,
        Err(AdmissionError::Rejected(reason)) => {
            tracing::debug!(outcome = "rejected", reason = %reason.reason(), "room admission");
            return Err(ClaimFailure::Rejected(reason.into()));
        }
        Err(_) => return Err(ClaimFailure::Internal),
    };
    log_admission(&created);
    register_created_room(store, &created)
        .await
        .map_err(|()| ClaimFailure::Internal)?;
    Ok(created)
}

/// Creation path: admit, register, then run the join against the new slug.
async fn create_and_join(
    store: &Store,
    parsed: &JoinPayload,
    caller: &Caller,
    requested: Option<&str>,
    config: &WsConfig,
    now_ms: i64,
) -> Vec<Value> {
    let created = match claim_room(store, caller, requested, config).await {
        Ok(created) => created,
        Err(ClaimFailure::Rejected(reason)) => {
            return vec![rejected_event(reason, requested)];
        }
        Err(ClaimFailure::Internal) => return vec![internal_error()],
    };
    join_room(
        store,
        &created.slug,
        parsed,
        caller,
        config.youtube_iframe_default,
        now_ms,
    )
    .await
}

/// Run the full join flow against Valkey.
///
/// Returns exactly one `room:join:rejected` (or `room:error`) on failure, or
/// `room:snapshot` + `session:capabilities` + `room:control` on success.
/// A fresh claim also registers the room in the SQL registry
/// from its creation-time state, so My Rooms lists it and the sweeper sees
/// it; registry failures fail closed. `None` (tests) skips the registration.
pub async fn handle_join_live(
    store: &Store,
    payload: &Value,
    account: Option<Caller>,
    config: &WsConfig,
    now_ms: i64,
) -> Vec<Value> {
    let Ok(parsed) = parse_join_payload(payload) else {
        return vec![rejected_event(JoinReject::SlugInvalid, None)];
    };
    let requested = parsed
        .room_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let caller = match resolve_caller(&parsed, account) {
        Ok(caller) => caller,
        Err(reason) => return vec![rejected_event(reason, requested)],
    };
    let room_key = requested.unwrap_or_default();
    if room_key.is_empty() {
        return create_and_join(store, &parsed, &caller, requested, config, now_ms).await;
    }
    // Missing room falls through to the creation path. A claim race that
    // loses to a concurrent creator returns the winner's record
    // (`created: false`) and joins it.
    match join_existing_room(store, room_key, &parsed, &caller, config, now_ms).await {
        Ok(Some(events)) => events,
        Ok(None) => create_and_join(store, &parsed, &caller, requested, config, now_ms).await,
        Err(()) => vec![internal_error()],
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
) -> Vec<Value> {
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = caller
    {
        match store.live.identity_hash(room_id, user_id).await {
            Ok(Some(hash)) => match verify_secret_async(user_secret, &hash).await {
                Ok(true) => {}
                Ok(false) => {
                    return vec![rejected_event(JoinReject::IdentityMismatch, Some(room_id))];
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
    let updated = room_state_update(store, room_id, |state| {
        // Sync gate, re-validated on every CAS retry.
        join_core::apply_join(state, caller, payload, now_ms)
    })
    .await;
    let (state, role) = match updated {
        Ok(ok) => ok,
        // Gate rejections answer exactly like the async gate did.
        Err(RoomStateUpdateError::Mutate(reason)) => {
            return vec![rejected_event(reason, Some(room_id))];
        }
        // Claimed between the existence check and now (deleted or raced):
        // fail closed rather than joining a phantom room.
        Err(_) => return vec![internal_error()],
    };
    join_core::join_events(&state, room_id, caller, role, youtube_iframe_default)
}

/// Live join flow on the live store (Valkey and SQL).
#[cfg(test)]
mod live_tests {
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn live_join_creates_and_rejoins() {
        let store = bakawatch_store::test_helpers::live_store().await;
        let config = WsConfig::test_config();
        let slug = "t09-live-room";
        let payload = json!({
            "roomId": slug,
            "userId": "live-anon",
            "userSecret": "live-secret",
            "sessionKind": "room",
        });
        // Anonymous callers cannot claim custom slugs: expect the reject.
        let events = handle_join_live(&store, &payload, None, &config, 1000).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["type"], "room:join:rejected");
        assert_eq!(events[0]["payload"]["reason"], "custom_slug_requires_login");

        // Random creation succeeds and persists the room + identity hash.
        let create = json!({
            "userId": "live-anon",
            "userSecret": "live-secret",
            "sessionKind": "room",
        });
        let events = handle_join_live(&store, &create, None, &config, 2000).await;
        assert_eq!(events[0]["type"], "room:snapshot");
        let room_id = events[0]["roomId"].as_str().expect("room id").to_owned();

        let stored = store
            .live
            .identity_hash(&room_id, "live-anon")
            .await
            .expect("identity hash");
        assert!(stored.is_some_and(|h| h.starts_with("$argon2id$")));
    }
}
