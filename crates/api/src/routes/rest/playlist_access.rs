//! Playlist-mutation auth for REST (`PLAN.md` §2.4).
//!
//! Self-contained helper the playlist REST handlers call before touching
//! state. It resolves the caller exactly like the room-deletion path does —
//! the session account, or the anonymous `userId + userSecret` pair (T06) —
//! derives the caller's room role from the stored room state, and then calls
//! the same gate decision the WS path calls
//! ([`crate::realtime::gate::can_mutate`]). No rule is duplicated here: owner
//! and moderator may mutate, guests may not, on every session kind (the gate
//! ignores the session kind, so REST passes
//! [`SessionKind::Room`](crate::realtime::dispatch::join::SessionKind::Room)
//! as the neutral kind).
//!
//! Divergence from the WS gate, by construction: the WS path gates on the
//! socket's joined role (set at `room:join`, refreshed on the next join
//! after a role change), while REST has no socket and reads the stored
//! participant row instead — owner by id match, else the stored participant
//! role, else the room's `default_join_role`. A role change lands in both
//! because joins and role updates persist the participant row.
//!
//! Anonymous callers verify against the stored identity hash
//! (verify-only: REST never mints identities, `room:join` owns that) and fail
//! closed. Unify with the room-settings REST auth (being built on master in
//! parallel) by moving this module's caller-resolution half next to that
//! helper and keeping the role-derivation half here.

use std::fmt::Debug;

use tower_sessions::Session;

use crate::auth::caller;
use bakasync_store::AccountRepo;
use bakasync_ws::realtime::admission::Caller;
use bakasync_ws::realtime::dispatch::join::SessionKind;
use bakasync_ws::realtime::gate::can_mutate;
use bakasync_ws::realtime::state::{Role, RoomState};

/// Read surface the playlist auth decision needs: the room record plus the
/// anonymous-identity check. Implemented for the production store (see
/// [`super::playlist_store`]); tests use an in-memory fake.
pub trait PlaylistAuthStore: Sync {
    /// Backend error; any error fails the request (never silent).
    type Error: Debug + Send;
    /// The persisted room record, or `None` when the room is unknown.
    fn load_state(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
    /// Whether `secret` verifies against the stored hash for `user_id`.
    fn identity_matches(
        &self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
}

/// Resolved caller plus room role for one playlist mutation request.
#[derive(Debug)]
pub struct PlaylistAccess {
    /// Who is asking (session account or verified anonymous pair).
    pub caller: Caller,
    /// The caller's room role (owner by id match, else stored participant
    /// role, else the room's default join role).
    pub role: Role,
}

/// Why [`authorize_playlist_mutation`] refused: the small error value the
/// REST handlers render as an RFC 9457 problem (a `Result<_, Response>`
/// would trip `result_large_err`: `Response` is ≥128 bytes).
#[derive(Debug, PartialEq, Eq)]
pub enum AuthDeny {
    /// The store failed; handlers answer `500 internal_error`.
    Internal,
    /// The caller may not mutate; handlers answer `403 unauthorized` with
    /// this detail.
    Unauthorized(&'static str),
}

fn denied(detail: &'static str) -> AuthDeny {
    AuthDeny::Unauthorized(detail)
}

/// Authorize one playlist mutation against `state`.
///
/// Resolution order mirrors the room-deletion REST path: the session account
/// wins when present, otherwise the body pair must be non-blank. Anonymous
/// pairs verify against the stored hash (fail-closed); unknown rooms are the
/// caller's problem to report, so this takes the already-loaded `state` and
/// only answers auth questions. Guests (and outsiders, who read as the
/// default join role) get `403 unauthorized`; store failures get `500
/// internal_error`.
pub async fn authorize_playlist_mutation<R, A>(
    rooms: &R,
    accounts: &A,
    session: &Session,
    state: &RoomState,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<PlaylistAccess, AuthDeny>
where
    R: PlaylistAuthStore,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let account = caller::session_account(accounts, session)
        .await
        .map_err(|_| AuthDeny::Internal)?;
    let actor: Caller = match account {
        Some(row) => caller::account_caller(&row),
        None => match (user_id, user_secret) {
            (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.to_owned(),
                    user_secret: secret.to_owned(),
                }
            }
            _ => {
                return Err(denied(
                    "authentication required: log in or provide the anonymous identity pair",
                ));
            }
        },
    };
    // Anonymous callers prove the pair against the stored hash (T06), the
    // same check the room-deletion path runs for anonymous owners — but for
    // every participant here, not just the owner. First-seen identities are
    // minted by `room:join`; REST only verifies, never stores.
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
        && !rooms
            .identity_matches(&state.room_id, user_id, user_secret)
            .await
            .map_err(|_| AuthDeny::Internal)?
    {
        return Err(denied("anonymous identity does not match this room"));
    }
    // Room role: owner by id match, else the stored participant row the join
    // and role-update paths persist, else the room's default join role (what
    // a joined socket without a stored row would gate as). The final call is
    // the shared gate decision, not a copy of it.
    let role = if actor.user_id() == state.owner_id {
        Role::Owner
    } else {
        state
            .participants
            .get(actor.user_id())
            .map_or(state.room_security.default_join_role, |participant| {
                participant.role
            })
    };
    if !can_mutate(SessionKind::Room, role) {
        return Err(denied(
            "owner or moderator role required for playlist mutations",
        ));
    }
    Ok(PlaylistAccess {
        caller: actor,
        role,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tower_sessions::MemoryStore;

    use super::*;
    use crate::auth::accounts::{RegisterOutcome, StoredAccount};
    use crate::auth::sessions::test_session;
    use bakasync_ws::realtime::identity::hash_secret;
    use bakasync_ws::realtime::state::{OwnerKind, Participant, create_room_state};

    /// Minimal in-memory [`PlaylistAuthStore`]: states plus identity hashes.
    #[derive(Default)]
    struct Fake {
        states: HashMap<String, RoomState>,
        identities: HashMap<(String, String), String>,
    }

    #[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
    impl PlaylistAuthStore for Fake {
        type Error = String;

        async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, String> {
            Ok(self.states.get(room_id).cloned())
        }

        async fn identity_matches(
            &self,
            room_id: &str,
            user_id: &str,
            secret: &str,
        ) -> Result<bool, String> {
            Ok(self
                .identities
                .get(&(room_id.to_owned(), user_id.to_owned()))
                .is_some_and(|hash| bakasync_ws::realtime::identity::verify_secret(secret, hash)))
        }
    }

    /// Anonymous sessions only: no uid is ever logged in here, so every
    /// account lookup misses. Signed-in decisions are covered by the
    /// integration tests in tests/playlist_rest.rs.
    #[derive(Clone, Copy)]
    struct Accounts;

    #[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
    impl bakasync_store::AccountRepo for Accounts {
        type Error = String;

        async fn create_account(
            &self,
            _username: &str,
            _password_hash: &str,
        ) -> Result<RegisterOutcome, String> {
            unimplemented!("unit tests never create accounts")
        }

        async fn find_by_username(&self, _username: &str) -> Result<Option<StoredAccount>, String> {
            Ok(None)
        }

        async fn find_by_uid(&self, _uid: &str) -> Result<Option<StoredAccount>, String> {
            Ok(None)
        }

        async fn set_disabled(&self, _uid: &str, _disabled: bool) -> Result<(), String> {
            Ok(())
        }

        async fn password_hash(&self, _uid: &str) -> Result<Option<String>, String> {
            Ok(None)
        }

        async fn set_password_hash(&self, _uid: &str, _hash: &str) -> Result<(), String> {
            Ok(())
        }

        async fn set_display_name(
            &self,
            _uid: &str,
            _display_name: Option<&str>,
        ) -> Result<(), String> {
            Ok(())
        }

        async fn delete_account(&self, _uid: &str) -> Result<bool, String> {
            Ok(false)
        }
    }

    fn state_with_roles() -> RoomState {
        let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 1);
        state
            .participants
            .insert("mod-1".to_owned(), Participant::new(Role::Moderator, 1));
        state
            .participants
            .insert("guest-1".to_owned(), Participant::new(Role::Guest, 1));
        state
    }

    fn fake() -> (Fake, Accounts) {
        let state = state_with_roles();
        let mut rooms = Fake::default();
        rooms.identities.insert(
            ("room-1".to_owned(), "owner-1".to_owned()),
            hash_secret("s-owner").unwrap(),
        );
        rooms.identities.insert(
            ("room-1".to_owned(), "mod-1".to_owned()),
            hash_secret("s-mod").unwrap(),
        );
        rooms.identities.insert(
            ("room-1".to_owned(), "guest-1".to_owned()),
            hash_secret("s-guest").unwrap(),
        );
        rooms.identities.insert(
            ("room-1".to_owned(), "stranger".to_owned()),
            hash_secret("s-stranger").unwrap(),
        );
        rooms.states.insert("room-1".to_owned(), state);
        (rooms, Accounts)
    }

    async fn decide(
        rooms: &Fake,
        accounts: &Accounts,
        state: &RoomState,
        user_id: Option<&str>,
        user_secret: Option<&str>,
    ) -> Result<Role, AuthDeny> {
        let session = test_session(MemoryStore::default());
        authorize_playlist_mutation(rooms, accounts, &session, state, user_id, user_secret)
            .await
            .map(|access| access.role)
    }

    fn denied(result: &Result<Role, AuthDeny>) -> bool {
        matches!(result, Err(AuthDeny::Unauthorized(_)))
    }

    #[tokio::test]
    async fn anonymous_owner_and_moderator_are_allowed() {
        let (rooms, accounts) = fake();
        let state = rooms.load_state("room-1").await.unwrap().unwrap();
        assert_eq!(
            decide(&rooms, &accounts, &state, Some("owner-1"), Some("s-owner")).await,
            Ok(Role::Owner)
        );
        assert_eq!(
            decide(&rooms, &accounts, &state, Some("mod-1"), Some("s-mod")).await,
            Ok(Role::Moderator)
        );
    }

    #[tokio::test]
    async fn anonymous_guest_and_stranger_are_denied() {
        let (rooms, accounts) = fake();
        let state = rooms.load_state("room-1").await.unwrap().unwrap();
        // Stored guest participant: role denies.
        assert!(denied(
            &decide(&rooms, &accounts, &state, Some("guest-1"), Some("s-guest")).await
        ));
        // Verified identity but no participant row: default join role
        // (guest) denies.
        assert!(denied(
            &decide(
                &rooms,
                &accounts,
                &state,
                Some("stranger"),
                Some("s-stranger")
            )
            .await
        ));
    }

    #[tokio::test]
    async fn wrong_secret_and_missing_pair_are_denied() {
        let (rooms, accounts) = fake();
        let state = rooms.load_state("room-1").await.unwrap().unwrap();
        assert!(denied(
            &decide(&rooms, &accounts, &state, Some("mod-1"), Some("wrong")).await
        ));
        assert!(denied(&decide(&rooms, &accounts, &state, None, None).await));
        assert!(denied(
            &decide(&rooms, &accounts, &state, Some("mod-1"), Some("")).await
        ));
        assert!(denied(
            &decide(&rooms, &accounts, &state, Some("  "), Some("s-mod")).await
        ));
    }

    #[tokio::test]
    async fn denials_carry_the_shared_gate_rule() {
        use bakasync_ws::realtime::dispatch::join::SessionKind;
        use bakasync_ws::realtime::gate::can_mutate;

        // The helper decides through the shared gate function, not a copy:
        // whatever `can_mutate` says for the derived role is the answer.
        let (rooms, accounts) = fake();
        let state = rooms.load_state("room-1").await.unwrap().unwrap();
        let session = test_session(MemoryStore::default());
        for (user, secret, role) in [
            ("owner-1", "s-owner", Role::Owner),
            ("mod-1", "s-mod", Role::Moderator),
        ] {
            let access = authorize_playlist_mutation(
                &rooms,
                &accounts,
                &session,
                &state,
                Some(user),
                Some(secret),
            )
            .await
            .expect("mutator allowed");
            assert_eq!(access.role, role);
            assert!(can_mutate(SessionKind::Room, access.role));
        }
        let deny = authorize_playlist_mutation(&rooms, &accounts, &session, &state, None, None)
            .await
            .expect_err("missing pair must be denied");
        assert!(matches!(deny, AuthDeny::Unauthorized(_)));
    }
}
