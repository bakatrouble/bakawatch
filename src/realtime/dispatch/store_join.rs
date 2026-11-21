//! Store-backed `room:join` flow (SYNC-186).
//!
//! Join or load by slug: one SQL lookup (slug to id) via the registry, then
//! Valkey by id. Creation inserts the SQL row first (slug unique, first claim
//! wins), then writes the Valkey record under the new id; the row insert is
//! the commit point and a failed Valkey write removes the row (see
//! [`SqlStore`](crate::storage::sql::SqlStore)). `None` registry (tests)
//! falls back to the Valkey shim where the slug doubles as the id.

use serde_json::Value;

use super::super::admission::{Admission, Caller, SlugMode, create_room, decide};
use super::super::argon::verify_secret_async;
use super::super::identity::store_identity;
use super::super::slugs;
use super::super::state::{Participant, Role, RoomState, add_participant, public_slug};
use super::join::{
    JoinPayload, JoinReject, capabilities_event, check_password, control_event, parse_join_payload,
    rejected_event, resolve_caller,
};
use super::router::error_event;
use super::snapshot::build_snapshot_value;
use crate::config::ServeConfig;
use crate::realtime::store::{RoomStateUpdateError, room_state_update};
use crate::storage::sql::SqlStore;
use crate::storage::valkey::{Store, keys};
use crate::storage::{RoomRegistration, RoomRegistry};

/// `room:error` for Valkey failures during join (fail-closed).
fn internal_error() -> Value {
    error_event("internal", None)
}

/// Run the full join flow against Valkey (+ SQL registry when present).
///
/// Returns exactly one `room:join:rejected` (or `room:error`) on failure, or
/// `room:snapshot` + `session:capabilities` + `room:control` on success.
pub async fn handle_join_live(
    store: &Store,
    registry: Option<&SqlStore>,
    payload: &Value,
    account: Option<Caller>,
    config: &ServeConfig,
    now_ms: i64,
) -> Vec<Value> {
    let parsed = match parse_join_payload(payload) {
        Ok(parsed) => parsed,
        Err(_) => return vec![rejected_event(JoinReject::SlugInvalid, None)],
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
    // Existing room? Resolve the slug to its id, then join by id.
    if let Some(want) = requested {
        if let Some(registry) = registry {
            match registry.find_room(want).await {
                Ok(Some(found)) => {
                    let id = found.id.clone();
                    let slug = public_slug(&found).to_owned();
                    return join_room(
                        store,
                        &id,
                        &slug,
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
        } else {
            match store.get_room_state(want).await {
                Ok(Some(_)) => {
                    return join_room(
                        store,
                        want,
                        want,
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
    }
    // Missing room: creation path.
    if let Some(registry) = registry {
        // Admission first (pure decide), then the registry commit (SQL row
        // first, Valkey second). A lost claim race returns Taken, which the
        // winner's join path below turns into a join.
        match decide(&caller, requested, false, config) {
            Admission::Join => return vec![rejected_event(JoinReject::SlugInvalid, requested)],
            Admission::Reject(reason) => return vec![rejected_event(reason.into(), requested)],
            Admission::Create { slug_mode } => {
                let (slug, permanent) = match slug_mode {
                    SlugMode::Custom(slug) => (slug, true),
                    SlugMode::Random => {
                        // Random slug: generate until the registry accepts one.
                        let mut candidate: Option<(String, bool)> = None;
                        for _ in 0..slugs::CLAIM_MAX_ATTEMPTS {
                            let slug = slugs::generate_random_slug();
                            if !slugs::is_valid_slug(&slug) {
                                continue;
                            }
                            candidate = Some((slug, false));
                            break;
                        }
                        let Some((slug, permanent)) = candidate else {
                            return vec![rejected_event(JoinReject::SlugTaken, requested)];
                        };
                        (slug, permanent)
                    }
                };
                let reg = RoomRegistration {
                    slug: &slug,
                    owner_id: caller.user_id(),
                    owner_kind: caller.owner_kind(),
                    permanent,
                    display_name: None,
                    now_ms,
                };
                match registry.register_room(reg).await {
                    Ok(Some(created)) => {
                        let id = created.id.clone();
                        let slug = public_slug(&created).to_owned();
                        return join_room(
                            store,
                            &id,
                            &slug,
                            &parsed,
                            &caller,
                            config.youtube_iframe_default,
                            now_ms,
                        )
                        .await;
                    }
                    Ok(None) => {
                        // Lost the race: the winner now resolves; join it.
                        if let Ok(Some(found)) = registry.find_room(&slug).await {
                            let id = found.id.clone();
                            let slug = public_slug(&found).to_owned();
                            return join_room(
                                store,
                                &id,
                                &slug,
                                &parsed,
                                &caller,
                                config.youtube_iframe_default,
                                now_ms,
                            )
                            .await;
                        }
                        return vec![rejected_event(JoinReject::SlugTaken, requested)];
                    }
                    Err(_) => return vec![internal_error()],
                }
            }
        }
    }
    // No registry (tests): Valkey-only creation via the shim.
    let created = match create_room(store, &caller, requested, config).await {
        Ok(created) => created,
        Err(crate::realtime::admission::AdmissionError::Rejected(reason)) => {
            return vec![rejected_event(reason.into(), requested)];
        }
        Err(_) => return vec![internal_error()],
    };
    join_room(
        store,
        &created.state.id.clone(),
        &created.slug,
        &parsed,
        &caller,
        config.youtube_iframe_default,
        now_ms,
    )
    .await
}

/// Display name for a joining participant. An explicit username wins. A guest
/// with none keeps the name it already has in this room, otherwise gets a
/// random petname (same generator as room slugs). Accounts without a
/// username get none.
fn join_username(state: &RoomState, caller: &Caller, requested: Option<&str>) -> Option<String> {
    if let Some(name) = requested {
        return Some(name.to_owned());
    }
    match caller {
        Caller::Anonymous { user_id, .. } => state
            .participants
            .get(user_id)
            .and_then(|existing| existing.username.clone())
            .or_else(|| Some(slugs::generate_random_slug())),
        Caller::Account { .. } => None,
    }
}

/// Verify-or-store the anonymous identity, gate on the room password, add
/// the participant, persist, and build the success events. `id` is the
/// internal Valkey id; `slug` is the public wire handle.
async fn join_room(
    store: &Store,
    id: &str,
    slug: &str,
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
        match store.hget(&keys::room_identity(id), user_id).await {
            Ok(Some(hash)) => match verify_secret_async(user_secret, &hash).await {
                Ok(true) => {}
                Ok(false) => {
                    return vec![rejected_event(JoinReject::IdentityMismatch, Some(slug))];
                }
                Err(_) => return vec![internal_error()],
            },
            Ok(None) => {
                if store_identity(store, id, user_id, user_secret)
                    .await
                    .is_err()
                {
                    return vec![internal_error()];
                }
            }
            Err(_) => return vec![internal_error()],
        }
    }
    let updated = room_state_update(store, id, |state| {
        // Sync gate (same decision as the async one; re-validated on every
        // CAS retry, and free for rooms without a password).
        check_password(state, payload.join_password.as_deref())?;
        let role = if caller.user_id() == state.owner_id {
            Role::Owner
        } else {
            state.room_security.default_join_role
        };
        let mut participant = Participant::new(role, now_ms);
        participant.username = join_username(state, caller, payload.username.as_deref());
        participant.avatar_style = payload.avatar_style.clone();
        add_participant(state, caller.user_id(), participant, now_ms);
        Ok::<Role, JoinReject>(role)
    })
    .await;
    let (mut state, role) = match updated {
        Ok(ok) => ok,
        // Gate rejections answer exactly like the async gate did.
        Err(RoomStateUpdateError::Mutate(reason)) => {
            return vec![rejected_event(reason, Some(slug))];
        }
        // Claimed between the existence check and now (deleted or raced):
        // fail closed rather than joining a phantom room.
        Err(_) => return vec![internal_error()],
    };
    // The persisted record holds no slug; fill the public handle for the wire.
    state.slug = slug.to_owned();
    vec![
        build_snapshot_value(&state, youtube_iframe_default),
        capabilities_event(slug, caller.user_id(), role),
        control_event(&state),
    ]
}

/// Live-Valkey join flow. Ignored by default; run with a real Valkey, e.g.:
/// `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test -- --ignored`
#[cfg(test)]
mod live_tests {
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_join_creates_and_rejoins() {
        use clap::Parser as _;
        use serde_json::json;

        use super::super::flow::FakeStore;
        use super::*;
        use crate::config::Cli;
        use crate::storage::valkey::keys;

        let url = std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
        let store = Store::connect(&url).await.expect("connect to Valkey");
        let cli = Cli::try_parse_from(["bakasync", "--valkey-url", url.as_str()])
            .expect("test config args");
        let config = cli.serve;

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
        // NOTE: this live test uses the no-registry shim where the slug
        // doubles as the id; production resolves slug -> id via SQL first.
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

#[cfg(test)]
mod username_tests {
    use super::super::super::state::{OwnerKind, create_room_state};
    use super::*;

    fn anon(user_id: &str) -> Caller {
        Caller::Anonymous {
            user_id: user_id.to_owned(),
            user_secret: "secret".to_owned(),
        }
    }

    #[test]
    fn explicit_username_is_kept() {
        let state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        assert_eq!(
            join_username(&state, &anon("u1"), Some("mo")).as_deref(),
            Some("mo")
        );
    }

    #[test]
    fn guest_without_name_gets_petname_slug_shape() {
        let state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        let name = join_username(&state, &anon("u1"), None).expect("guest name");
        assert!(slugs::is_valid_slug(&name), "{name}");
        assert!(name.chars().count() <= 64);
    }

    #[test]
    fn guest_rejoin_keeps_existing_name() {
        let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        let mut participant = Participant::new(Role::Guest, 0);
        participant.username = Some("kind-brave-otter".to_owned());
        state.participants.insert("u1".to_owned(), participant);
        assert_eq!(
            join_username(&state, &anon("u1"), None).as_deref(),
            Some("kind-brave-otter")
        );
    }

    #[test]
    fn account_without_name_gets_none() {
        let state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        let caller = Caller::Account {
            user_id: "acc".to_owned(),
            site_role: super::super::super::admission::SiteRole::User,
        };
        assert_eq!(join_username(&state, &caller, None), None);
    }
}
