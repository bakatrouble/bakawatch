//! In-memory account backend for tests (no Valkey).
//!
//! [`FakeAccountStore`] implements [`AccountStore`](super::accounts::AccountStore)
//! (plus [`ThrottleStore`](crate::ratelimit::throttle::ThrottleStore)) backed
//! by locked maps: no TTL expiry on throttle counters, and `Clone` shares
//! the same backing maps. Split from `accounts.rs` to keep both files under
//! the 400-line soft cap; the struct is re-exported from `accounts` so
//! existing `crate::auth::accounts::FakeAccountStore` paths keep working.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use super::accounts::{AccountStore, ClaimOutcome, NewAccount, SITE_ROLE_USER, StoredAccount};

/// In-memory [`AccountStore`] (plus
/// [`ThrottleStore`](crate::ratelimit::throttle::ThrottleStore)) for tests:
/// no Valkey, no TTL expiry on throttle counters. Clone shares the same
/// backing maps.
#[derive(Debug, Clone, Default)]
pub struct FakeAccountStore {
    pub(crate) inner: Arc<Mutex<FakeAuthInner>>,
}

impl FakeAccountStore {
    /// Flip the disabled flag of one account (stands in for the A07 admin
    /// endpoint, which owns disabling in production).
    pub fn set_disabled(&self, uid: &str, disabled: bool) {
        if let Some(row) = self.inner.lock().unwrap().users.get_mut(uid) {
            row.disabled = disabled;
        }
    }

    /// Overwrite the password hash of one account (password change, A05).
    /// No-op for unknown uids.
    pub fn overwrite_password_hash(&self, uid: &str, hash: &str) {
        if let Some(row) = self.inner.lock().unwrap().users.get_mut(uid) {
            row.password_hash = hash.to_owned();
        }
    }

    /// Record `sid` as a live session of `uid`: test stand-in for the
    /// `user:{uid}:sessions` SET that `ValkeySessionStore` maintains.
    pub fn track_session(&self, uid: &str, sid: &str) {
        self.inner
            .lock()
            .unwrap()
            .sessions
            .entry(uid.to_owned())
            .or_default()
            .insert(sid.to_owned());
    }

    /// Identity keys indexed for `uid` (the `user:{uid}:oidc` members),
    /// sorted for deterministic tests.
    #[must_use]
    pub fn oidc_indexed(&self, uid: &str) -> Vec<String> {
        let mut members: Vec<String> = self
            .inner
            .lock()
            .unwrap()
            .oidc_index
            .get(uid)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        members.sort();
        members
    }

    /// Session ids tracked for `uid` (sorted, for deterministic tests).
    #[must_use]
    pub fn session_ids(&self, uid: &str) -> Vec<String> {
        let mut ids: Vec<String> = self
            .inner
            .lock()
            .unwrap()
            .sessions
            .get(uid)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        ids.sort();
        ids
    }

    /// Forget `sid` for `uid`; no-op when absent.
    pub fn forget_session(&self, uid: &str, sid: &str) {
        if let Some(set) = self.inner.lock().unwrap().sessions.get_mut(uid) {
            set.remove(sid);
        }
    }

    /// Set the site role of one account (stands in for the A07 admin
    /// endpoint, which owns role changes in production).
    pub fn set_site_role(&self, uid: &str, role: &str) {
        if let Some(row) = self.inner.lock().unwrap().users.get_mut(uid) {
            row.site_role = role.to_owned();
        }
    }

    /// Members of the `user:index` SET (every claimed uid, sorted). Mirrors
    /// the `SADD user:index` the production claim Lua scripts perform.
    #[must_use]
    pub fn user_index_members(&self) -> Vec<String> {
        let mut members: Vec<String> = self
            .inner
            .lock()
            .unwrap()
            .user_index
            .iter()
            .cloned()
            .collect();
        members.sort();
        members
    }
}

#[derive(Debug, Default)]
pub(crate) struct FakeAuthInner {
    /// Full name-claim key → uid.
    pub(crate) names: std::collections::HashMap<String, String>,
    /// uid → account row.
    pub(crate) users: std::collections::HashMap<String, StoredAccount>,
    /// Every claimed uid (mirrors `user:index` in Valkey).
    pub(crate) user_index: HashSet<String>,
    /// uid → live session ids (test stand-in for `user:{uid}:sessions`).
    pub(crate) sessions: std::collections::HashMap<String, HashSet<String>>,
    /// Throttle counters (no expiry; tests stay under the window).
    pub(crate) fails: std::collections::HashMap<String, u64>,
    /// Full identity key (`user:identity:{provider}:{sub}`) → uid.
    pub(crate) identities: std::collections::HashMap<String, String>,
    /// uid → reverse index of linked identity keys (`user:{uid}:oidc`
    /// members); mirrors the Valkey set the link/unlink scripts maintain.
    pub(crate) oidc_index: std::collections::HashMap<String, HashSet<String>>,
    /// uid → identities SET members (e.g. `local`, `oidc`).
    pub(crate) user_identities: std::collections::HashMap<String, HashSet<String>>,
}

impl AccountStore for FakeAccountStore {
    type Error = std::convert::Infallible;

    async fn claim_account(&self, new: NewAccount<'_>) -> Result<ClaimOutcome, Self::Error> {
        let mut guard = self.inner.lock().unwrap();
        if guard.names.contains_key(new.name_key) {
            return Ok(ClaimOutcome::NameTaken);
        }
        if guard.users.contains_key(new.uid) {
            return Ok(ClaimOutcome::UidCollision);
        }
        guard
            .names
            .insert(new.name_key.to_owned(), new.uid.to_owned());
        guard.user_index.insert(new.uid.to_owned());
        guard.users.insert(
            new.uid.to_owned(),
            StoredAccount {
                uid: new.uid.to_owned(),
                username: new.username.to_owned(),
                password_hash: new.password_hash.to_owned(),
                site_role: SITE_ROLE_USER.to_owned(),
                disabled: false,
                created_at: new.created_at.to_owned(),
            },
        );
        Ok(ClaimOutcome::Created)
    }

    async fn lookup_uid(&self, name_key: &str) -> Result<Option<String>, Self::Error> {
        Ok(self.inner.lock().unwrap().names.get(name_key).cloned())
    }

    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        Ok(self.inner.lock().unwrap().users.get(uid).cloned())
    }
}

impl crate::ratelimit::throttle::ThrottleStore for FakeAccountStore {
    type Error = std::convert::Infallible;

    async fn fail_count(&self, key: &str) -> Result<u64, Self::Error> {
        Ok(self
            .inner
            .lock()
            .unwrap()
            .fails
            .get(key)
            .copied()
            .unwrap_or(0))
    }

    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, Self::Error> {
        Ok(self
            .inner
            .lock()
            .unwrap()
            .fails
            .contains_key(key)
            .then_some(60))
    }

    async fn record_fail(&self, key: &str, _ttl_secs: u64) -> Result<u64, Self::Error> {
        let mut guard = self.inner.lock().unwrap();
        let n = guard.fails.get(key).copied().unwrap_or(0) + 1;
        guard.fails.insert(key.to_owned(), n);
        Ok(n)
    }
}

/// In-memory [`AdminBackend`](crate::routes::admin_store::AdminBackend)
/// for the session-revocation path: accounts delegate to the maps above,
/// the room list is empty (the auth fake tracks no rooms), and audit
/// appends are accepted and dropped. Uses the default per-session revoke
/// loop (no fast path), like every non-Valkey backend.
impl crate::routes::admin_store::AdminBackend for FakeAccountStore {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        let mut rows: Vec<StoredAccount> =
            self.inner.lock().unwrap().users.values().cloned().collect();
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        FakeAccountStore::set_site_role(self, uid, role);
        Ok(())
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        FakeAccountStore::set_disabled(self, uid, disabled);
        Ok(())
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        Ok(FakeAccountStore::session_ids(self, uid))
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        FakeAccountStore::forget_session(self, uid, sid);
        Ok(())
    }

    async fn append_audit(&self, _entry_json: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn list_room_states(
        &self,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        Ok(Vec::new())
    }
}
