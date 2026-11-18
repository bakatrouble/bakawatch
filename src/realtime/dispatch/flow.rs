//! Join flow against an in-memory store (`PLAN.md` §2.8, §2.4, T09).
//!
//! [`handle_join_fake`] runs admission ([`decide`](crate::realtime::admission::decide)),
//! the anonymous-identity check, the room-password gate, participant insert,
//! and S2C emission, all against [`FakeStore`] — no network. The production
//! path against Valkey swaps the store for
//! [`crate::realtime::admission::create_room`] plus
//! [`crate::realtime::identity`] and persists with
//! [`crate::store::Store`]; the decision order here mirrors it.

use std::collections::HashMap;

use serde_json::Value;
use tokio::sync::broadcast;

use super::super::admission::{Admission, Caller, SlugMode, decide};
use super::super::identity;
use super::super::slugs;
use super::super::state::{Participant, Role, RoomState, add_participant, create_room_state};
use super::join::{
    JoinPayload, JoinReject, capabilities_event, check_password, control_event, parse_join_payload,
    rejected_event, resolve_caller,
};
use super::snapshot::build_snapshot_value;
use crate::config::ServeConfig;

/// In-memory room + identity store for tests (no network).
#[derive(Debug)]
pub struct FakeStore {
    /// room id → state.
    pub rooms: HashMap<String, RoomState>,
    /// (room id, user id) → argon2id hash of the anonymous secret.
    identities: HashMap<(String, String), String>,
    /// `load` calls since creation: the pub/sub cache test asserts steady
    /// state performs zero of these.
    pub(crate) get_calls: u64,
    /// In-memory stand-in for Valkey pub/sub: `(channel, payload)` with the
    /// same `room:{id}:state` payloads as [`super::super::store`].
    pub(crate) bus: broadcast::Sender<(String, String)>,
}

impl Default for FakeStore {
    fn default() -> Self {
        Self {
            rooms: HashMap::new(),
            identities: HashMap::new(),
            get_calls: 0,
            bus: broadcast::channel(1024).0,
        }
    }
}

impl FakeStore {
    /// Counted room load: the fake analogue of a Valkey `GET`.
    pub fn counted_load(&mut self, room_id: &str) -> Option<RoomState> {
        self.get_calls += 1;
        self.rooms.get(room_id).cloned()
    }

    /// Mirror the CAS write path: bump `revision`, then publish the new
    /// record on `room:{id}:state`. Call after every successful fake
    /// mutation so the cache sees the same messages as on Valkey.
    pub fn commit_fake_write(&mut self, room_id: &str) {
        let Some(state) = self.rooms.get_mut(room_id) else {
            return;
        };
        state.revision = state.revision.saturating_add(1);
        let payload = super::super::store::state_publish_payload(state);
        let channel = crate::store::keys::room_state(room_id);
        let _ = self.bus.send((channel, payload));
    }

    /// Verify-or-store the anonymous identity, mirroring
    /// [`identity::verify_identity`] / [`identity::store_identity`].
    fn check_or_store_identity(
        &mut self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> Result<(), JoinReject> {
        let key = (room_id.to_owned(), user_id.to_owned());
        match self.identities.get(&key) {
            Some(hash) => {
                if identity::verify_secret(secret, hash) {
                    Ok(())
                } else {
                    Err(JoinReject::IdentityMismatch)
                }
            }
            None => {
                self.identities.insert(key, identity::hash_secret(secret));
                Ok(())
            }
        }
    }
}

/// Run the full join flow against a [`FakeStore`].
///
/// Returns the S2C events to fan out: exactly one `room:join:rejected` on
/// failure, or `room:snapshot` + `session:capabilities` + `room:control` on
/// success. Presence batches are cadence-driven (see
/// [`super::should_emit_presence_batch`]), not emitted inline here.
pub fn handle_join_fake(
    store: &mut FakeStore,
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
    // Existing rooms always join (§2.8); compare on the trimmed id.
    let room_key = requested.unwrap_or_default();
    if !room_key.is_empty() && store.rooms.contains_key(room_key) {
        return join_existing(
            store,
            room_key,
            &parsed,
            &caller,
            config.youtube_iframe_default,
            now_ms,
        );
    }
    match decide(&caller, requested, false, config) {
        Admission::Join => {
            // decide only joins when the room exists; unreachable here.
            vec![rejected_event(JoinReject::SlugInvalid, requested)]
        }
        Admission::Reject(reason) => vec![rejected_event(reason.into(), requested)],
        Admission::Create { slug_mode } => {
            let slug = match slug_mode {
                SlugMode::Random => match claim_random_fake(store) {
                    Some(slug) => slug,
                    None => return vec![rejected_event(JoinReject::SlugTaken, requested)],
                },
                SlugMode::Custom(slug) => slug,
            };
            create_and_join(
                store,
                &slug,
                &parsed,
                &caller,
                config.youtube_iframe_default,
                now_ms,
            )
        }
    }
}

/// Claim a free random slug in the fake store, mirroring
/// [`slugs::claim_random_slug`](crate::realtime::slugs::claim_random_slug).
fn claim_random_fake(store: &FakeStore) -> Option<String> {
    for _ in 0..slugs::CLAIM_MAX_ATTEMPTS {
        let candidate = slugs::generate_random_slug();
        if slugs::is_valid_slug(&candidate) && !store.rooms.contains_key(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Join a room known to exist: verify identity, gate on password, add the
/// participant, and emit snapshot + capabilities + control.
fn join_existing(
    store: &mut FakeStore,
    room_id: &str,
    payload: &JoinPayload,
    caller: &Caller,
    youtube_iframe_default: bool,
    now_ms: i64,
) -> Vec<Value> {
    if let Caller::Anonymous { user_secret, .. } = caller
        && store
            .check_or_store_identity(room_id, caller.user_id(), user_secret)
            .is_err()
    {
        return vec![rejected_event(JoinReject::IdentityMismatch, Some(room_id))];
    }
    let state = store.rooms.get_mut(room_id).expect("room exists");
    if check_password(state, payload.join_password.as_deref()).is_err() {
        let reason = if payload.join_password.as_deref().is_none_or(str::is_empty) {
            JoinReject::PasswordRequired
        } else {
            JoinReject::InvalidPassword
        };
        return vec![rejected_event(reason, Some(room_id))];
    }
    let role = if caller.user_id() == state.owner_id {
        Role::Owner
    } else {
        state.room_security.default_join_role
    };
    let mut participant = Participant::new(role, now_ms);
    participant.username = payload.username.clone();
    participant.avatar_style = payload.avatar_style.clone();
    add_participant(state, caller.user_id(), participant, now_ms);
    let snapshot = build_snapshot_value(state, youtube_iframe_default);
    let capabilities = capabilities_event(room_id, caller.user_id(), role);
    let control = control_event(state);
    // Participant insert is a write: publish so pub/sub caches stay fresh.
    store.commit_fake_write(room_id);
    vec![snapshot, capabilities, control]
}

/// Create a fresh room owned by the caller, then join it the same way.
fn create_and_join(
    store: &mut FakeStore,
    slug: &str,
    payload: &JoinPayload,
    caller: &Caller,
    youtube_iframe_default: bool,
    now_ms: i64,
) -> Vec<Value> {
    let state = create_room_state(slug, caller.user_id(), caller.owner_kind(), now_ms);
    store.rooms.insert(slug.to_owned(), state);
    if let Caller::Anonymous { user_secret, .. } = caller {
        let _ = store.check_or_store_identity(slug, caller.user_id(), user_secret);
    }
    join_existing(store, slug, payload, caller, youtube_iframe_default, now_ms)
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;
    use serde_json::json;

    use super::super::super::room_security::set_join_password;
    use super::*;
    use crate::config::Cli;

    fn test_config(allow_anonymous: bool) -> ServeConfig {
        let mut argv = vec!["bakasync", "--valkey-url", "redis://valkey:6379"];
        if !allow_anonymous {
            argv.push("--allow-anonymous=false");
        }
        Cli::try_parse_from(argv).expect("test config args").serve
    }

    fn anon_payload(room: Option<&str>) -> Value {
        json!({
            "roomId": room,
            "userId": "anon-1",
            "userSecret": "secret-1",
            "sessionKind": "room",
        })
    }

    fn account() -> Caller {
        Caller::Account {
            user_id: "user-1".to_owned(),
            site_role: crate::realtime::admission::SiteRole::User,
        }
    }

    fn join_types(events: &[Value]) -> Vec<&str> {
        events
            .iter()
            .map(|e| e["type"].as_str().expect("event type"))
            .collect()
    }

    #[test]
    fn anonymous_join_creates_with_random_slug_then_rejoins() {
        let config = test_config(true);
        let mut store = FakeStore::default();
        // No roomId: random creation (the landing flow).
        let events = handle_join_fake(&mut store, &anon_payload(None), None, &config, 1000);
        assert_eq!(
            join_types(&events),
            vec!["room:snapshot", "session:capabilities", "room:control"]
        );
        let room_id = events[0]["roomId"].as_str().expect("room id").to_owned();
        assert!(slugs::is_valid_slug(&room_id));
        assert_eq!(
            store.rooms.get(&room_id).expect("persisted").owner_id,
            "anon-1"
        );

        // Rejoin with the same pair succeeds; a wrong secret does not.
        let again = handle_join_fake(
            &mut store,
            &anon_payload(Some(&room_id)),
            None,
            &config,
            2000,
        );
        assert_eq!(
            join_types(&again),
            vec!["room:snapshot", "session:capabilities", "room:control"]
        );
        let wrong = handle_join_fake(
            &mut store,
            &json!({"roomId": room_id, "userId": "anon-1", "userSecret": "nope"}),
            None,
            &config,
            3000,
        );
        assert_eq!(wrong[0]["type"], "room:join:rejected");
        assert_eq!(wrong[0]["payload"]["reason"], "identity_mismatch");
    }

    #[test]
    fn anonymous_custom_slug_needs_login_and_bare_join_rejects() {
        let config = test_config(true);
        let mut store = FakeStore::default();
        let events = handle_join_fake(
            &mut store,
            &anon_payload(Some("my-room")),
            None,
            &config,
            1000,
        );
        assert_eq!(events[0]["type"], "room:join:rejected");
        assert_eq!(events[0]["payload"]["reason"], "custom_slug_requires_login");

        // Account callers may claim the custom slug.
        let created = handle_join_fake(
            &mut store,
            &anon_payload(Some("my-room")),
            Some(account()),
            &config,
            2000,
        );
        assert_eq!(
            join_types(&created),
            vec!["room:snapshot", "session:capabilities", "room:control"]
        );

        // No identity pair and no session: identity_mismatch, never anonymous.
        let bare = handle_join_fake(
            &mut store,
            &json!({"roomId": "my-room"}),
            None,
            &config,
            3000,
        );
        assert_eq!(bare[0]["payload"]["reason"], "identity_mismatch");
    }

    #[test]
    fn wrong_password_rejected_and_snapshot_hides_secrets() {
        let config = test_config(true);
        let mut store = FakeStore::default();
        let created = handle_join_fake(
            &mut store,
            &anon_payload(Some("locked")),
            Some(account()),
            &config,
            1000,
        );
        assert_eq!(created[0]["type"], "room:snapshot");
        set_join_password(
            store.rooms.get_mut("locked").expect("room"),
            "s3cret-pw",
            1500,
        )
        .expect("set password");

        let missing = handle_join_fake(
            &mut store,
            &anon_payload(Some("locked")),
            None,
            &config,
            2000,
        );
        assert_eq!(missing[0]["payload"]["reason"], "password_required");
        let wrong = handle_join_fake(
            &mut store,
            &json!({"roomId": "locked", "userId": "anon-9", "userSecret": "s9",
                    "joinPassword": "wrong"}),
            None,
            &config,
            3000,
        );
        assert_eq!(wrong[0]["payload"]["reason"], "invalid_password");

        // controlToken is dropped: it parses fine and is ignored.
        let with_token = handle_join_fake(
            &mut store,
            &json!({"roomId": "locked", "userId": "anon-9", "userSecret": "s9",
                    "joinPassword": "s3cret-pw", "controlToken": "legacy"}),
            None,
            &config,
            4000,
        );
        assert_eq!(
            join_types(&with_token),
            vec!["room:snapshot", "session:capabilities", "room:control"]
        );
        let text = serde_json::to_string(&with_token[0]).expect("serialize snapshot");
        assert!(!text.contains("joinPasswordHash"), "hash leaked");
        assert!(!text.contains("joinPasswordSalt"), "salt leaked");
    }
}
