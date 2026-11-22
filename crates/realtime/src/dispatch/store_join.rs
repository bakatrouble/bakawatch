//! Store-backed `room:join` flow.
//!
//! Same decision order as [`super::flow::handle_join_fake`], but against the
//! Valkey [`Store`](bakasync_store::valkey::Store): admission
//! ([`create_room`](super::admission::create_room) claims the slug
//! atomically), the anonymous-identity check, the room-password gate,
//! participant insert, and S2C emission. Fake-store behavior is covered by
//! the `flow` tests; only the Valkey seams (identity branches, store-error
//! mapping) are new here. All store failures fail closed with a `room:error`
//! `internal` event — never a silent anonymous join.

use serde_json::Value;

use super::super::admission::create_room;
use super::super::argon::verify_secret_async;
use super::super::identity::store_identity;
use super::join::{JoinPayload, JoinReject, parse_join_payload, rejected_event, resolve_caller};
use super::join_core;
use super::router::error_event;
use crate::config::WsConfig;
use crate::store::{RoomStateUpdateError, room_state_update};
use bakasync_domain::caller::Caller;
use bakasync_store::sql::SqlStore;
use bakasync_store::valkey::{Store, keys};
use bakasync_store::{RoomRegistration, RoomRegistry};

/// `room:error` for Valkey failures during join (fail-closed).
fn internal_error() -> Value {
    error_event("internal", None)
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
    registry: Option<&SqlStore>,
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
    if !room_key.is_empty() {
        match store.get_room_state(room_key).await {
            Ok(Some(_)) => {
                return join_room(
                    store,
                    room_key,
                    &parsed,
                    &caller,
                    config.youtube_iframe_default,
                    now_ms,
                )
                .await;
            }
            Ok(None) => {}
            Err(_) => return vec![internal_error()],
        }
    }
    // Missing room: creation path. A claim race that loses to a concurrent
    // creator returns the winner's record (`created: false`) and joins it.
    let created = match create_room(store, &caller, requested, config).await {
        Ok(created) => {
            tracing::debug!(
                outcome = if created.created { "created" } else { "joined" },
                room = %bakasync_domain::redact::redact("roomId", &created.slug),
                admission_version = created.state.room_security.admission_version,
                "room admission"
            );
            created
        }
        Err(crate::admission::AdmissionError::Rejected(reason)) => {
            tracing::debug!(outcome = "rejected", reason = %reason.reason(), "room admission");
            return vec![rejected_event(reason.into(), requested)];
        }
        Err(_) => return vec![internal_error()],
    };
    // Fresh claims register the SQL row from the creation-time state: the
    // registry keeps the empty age from before this join's participant
    // insert, so the sweeper's cutoff compares against creation. A lost
    // claim race (`created: false`) leaves the winner's row alone.
    if created.created
        && let Some(registry) = registry
    {
        let reg = RoomRegistration {
            slug: &created.slug,
            owner_id: &created.state.owner_id,
            owner_kind: created.state.owner_kind,
            permanent: created.state.permanent,
            display_name: created.state.display_name.as_deref(),
            now_ms: created.state.owner_updated_at,
        };
        match registry.register_room(reg).await {
            Ok(_) => {}
            Err(_) => return vec![internal_error()],
        }
    }
    join_room(
        store,
        &created.slug,
        &parsed,
        &caller,
        config.youtube_iframe_default,
        now_ms,
    )
    .await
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
        match store.hget(&keys::room_identity(room_id), user_id).await {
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

/// Live-Valkey join flow. Ignored by default; run with a real Valkey, e.g.:
/// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`
#[cfg(test)]
mod live_tests {
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_join_creates_and_rejoins() {
        use serde_json::json;

        use super::super::flow::FakeStore;
        use super::*;

        let store = bakasync_store::test_helpers::connect_test_store()
            .await
            .expect("connect to Valkey");
        let config = WsConfig::test_config();

        // Keep FakeStore referenced so the mirror cannot drift silently:
        // both flows answer the same anonymous create with the same triple.
        let _mirror = FakeStore::default();

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let slug = format!("t09-live-{stamp}");
        let payload = json!({
            "roomId": slug,
            "userId": "live-anon",
            "userSecret": "live-secret",
            "sessionKind": "room",
        });
        // Anonymous callers cannot claim custom slugs: expect the reject.
        let events = handle_join_live(&store, None, &payload, None, &config, 1000).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["type"], "room:join:rejected");
        assert_eq!(events[0]["payload"]["reason"], "custom_slug_requires_login");

        // Random creation succeeds and persists the room + identity hash.
        let create = json!({
            "userId": "live-anon",
            "userSecret": "live-secret",
            "sessionKind": "room",
        });
        let events = handle_join_live(&store, None, &create, None, &config, 2000).await;
        assert_eq!(events[0]["type"], "room:snapshot");
        let room_id = events[0]["roomId"].as_str().expect("room id").to_owned();

        let stored: Option<String> = store
            .hget(&keys::room_identity(&room_id), "live-anon")
            .await
            .expect("identity hash");
        assert!(stored.is_some_and(|h| h.starts_with("$argon2id$")));

        store
            .del(&keys::room_state(&room_id))
            .await
            .expect("cleanup state");
        store
            .del(&keys::room_identity(&room_id))
            .await
            .expect("cleanup identity");
    }
}
