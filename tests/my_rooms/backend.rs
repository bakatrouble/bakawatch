//! Fake [`AdminBackend`](bakasync_store::admin::AdminBackend) for the
//! `my_rooms` tests: account rows delegate to [`KevyStore`], rooms live in
//! the in-process maps above.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::support::kevy_store::KevyStore;

use bakasync_api::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
};
use bakasync_api::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use bakasync_store::admin::AdminBackend;

/// In-memory [`AdminBackend`] for tests: accounts delegate to
/// [`KevyStore`]; rooms live in the in-process test backend.
#[derive(Debug, Clone, Default)]
pub(crate) struct FakeMyRoomsBackend {
    pub(crate) accounts: KevyStore,
    rooms: Arc<Mutex<HashMap<String, bakasync_ws::realtime::state::RoomState>>>,
    owner_rooms: Arc<Mutex<HashMap<String, std::collections::HashSet<String>>>>,
}

impl FakeMyRoomsBackend {
    pub(crate) fn put_room(&self, state: &bakasync_ws::realtime::state::RoomState) {
        self.rooms
            .lock()
            .expect("fake rooms lock")
            .insert(state.room_id.clone(), state.clone());
        if state.owner_kind == bakasync_ws::realtime::state::OwnerKind::User {
            self.owner_rooms
                .lock()
                .expect("fake owner index lock")
                .entry(state.owner_id.clone())
                .or_default()
                .insert(state.room_id.clone());
        }
    }
}

impl AccountStore for FakeMyRoomsBackend {
    type Error = String;

    async fn claim_account(&self, new: NewAccount<'_>) -> Result<ClaimOutcome, Self::Error> {
        self.accounts.claim_account(new).await
    }

    async fn lookup_uid(&self, name_key: &str) -> Result<Option<String>, Self::Error> {
        self.accounts.lookup_uid(name_key).await
    }

    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        self.accounts.load_account(uid).await
    }
}

impl OidcStore for FakeMyRoomsBackend {
    async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        self.accounts.lookup_identity(provider, sub).await
    }

    async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, Self::Error> {
        self.accounts.claim_oidc_account(new).await
    }

    async fn load_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        self.accounts.load_identities(uid).await
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl AdminBackend for FakeMyRoomsBackend {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        Ok(Vec::new())
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminBackend::set_site_role(&self.accounts, uid, role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.accounts, uid, disabled).await
    }

    async fn live_session_ids(&self, _uid: &str) -> Result<Vec<String>, Self::Error> {
        Ok(Vec::new())
    }

    async fn forget_session(&self, _uid: &str, _sid: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn append_audit(&self, _entry_json: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn list_room_states(
        &self,
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .values()
            .cloned()
            .collect())
    }

    async fn list_owned_room_states(
        &self,
        uid: &str,
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        // Mirrors the production path: the owner index set, then only
        // those states in one pass.
        let ids: Vec<String> = self
            .owner_rooms
            .lock()
            .expect("fake owner index lock")
            .get(uid)
            .map_or_default(|set| set.iter().cloned().collect());
        let rooms = self.rooms.lock().expect("fake rooms lock");
        let is_owned = |saved: &&bakasync_ws::realtime::state::RoomState| {
            saved.owner_kind == bakasync_ws::realtime::state::OwnerKind::User
                && saved.owner_id == uid
        };
        Ok(ids
            .iter()
            .filter_map(|id| rooms.get(id))
            .filter(is_owned)
            .cloned()
            .collect())
    }
}

/// SYNC-162 repositories: the account rows delegate to the in-process
/// test backend, the rooms to the fake maps above.
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_store::AccountRepo for FakeMyRoomsBackend {
    type Error = String;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        register_account(self, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        bakasync_api::auth::accounts::find_account_by_name(self, username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        self.accounts.load_account(uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.accounts, uid, disabled).await
    }

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        Ok(self
            .accounts
            .load_account(uid)
            .await?
            .map(|row| row.password_hash))
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        self.accounts.hset(
            &bakasync_store::valkey::keys::user(uid),
            "password_hash",
            hash,
        );
        Ok(())
    }

    async fn set_display_name(&self, uid: &str, name: Option<&str>) -> Result<(), Self::Error> {
        self.accounts.hset(
            &bakasync_store::valkey::keys::user(uid),
            "displayName",
            name.unwrap_or(""),
        );
        Ok(())
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        bakasync_store::AccountRepo::delete_account(&self.accounts, uid).await
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_store::RoomRegistry for FakeMyRoomsBackend {
    type Error = String;

    async fn register_room(
        &self,
        reg: bakasync_store::RoomRegistration<'_>,
    ) -> Result<Option<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        let slug = reg.slug.trim().to_lowercase();
        if slug.is_empty() || slug.len() > 128 {
            return Ok(None);
        }
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        if rooms.contains_key(&slug) {
            return Ok(None);
        }
        let mut state = bakasync_ws::realtime::state::create_room_state(
            &slug,
            reg.owner_id,
            reg.owner_kind,
            reg.now_ms,
        );
        state.permanent = reg.permanent;
        state.display_name = reg.display_name.map(str::to_owned);
        rooms.insert(slug.clone(), state.clone());
        drop(rooms);
        if reg.owner_kind == bakasync_ws::realtime::state::OwnerKind::User {
            self.owner_rooms
                .lock()
                .expect("fake owner index lock")
                .entry(reg.owner_id.to_owned())
                .or_default()
                .insert(slug);
        }
        Ok(Some(state))
    }

    async fn find_room(
        &self,
        slug: &str,
    ) -> Result<Option<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(slug)
            .cloned())
    }

    async fn list_owned_rooms(
        &self,
        uid: &str,
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        AdminBackend::list_owned_room_states(self, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        let owner = self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(room_id)
            .filter(|state| state.owner_kind == bakasync_ws::realtime::state::OwnerKind::User)
            .map(|state| state.owner_id.clone());
        self.rooms.lock().expect("fake rooms lock").remove(room_id);
        if let Some(uid) = owner
            && let Some(set) = self
                .owner_rooms
                .lock()
                .expect("fake owner index lock")
                .get_mut(&uid)
        {
            set.remove(room_id);
        }
        Ok(())
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<bakasync_store::RenameOutcome, Self::Error> {
        let old_slug = old_slug.trim().to_lowercase();
        let new_slug = new_slug.trim().to_lowercase();
        if old_slug.is_empty() {
            return Ok(bakasync_store::RenameOutcome::NotFound);
        }
        if new_slug.is_empty() {
            return Ok(bakasync_store::RenameOutcome::Taken);
        }
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        if old_slug == new_slug {
            let state = rooms.get(&old_slug).cloned();
            return Ok(match state {
                Some(state) => bakasync_store::RenameOutcome::Renamed(state.into()),
                None => bakasync_store::RenameOutcome::NotFound,
            });
        }
        if !rooms.contains_key(&old_slug) {
            return Ok(bakasync_store::RenameOutcome::NotFound);
        }
        if rooms.contains_key(&new_slug) {
            return Ok(bakasync_store::RenameOutcome::Taken);
        }
        let mut state = rooms.remove(&old_slug).expect("room exists");
        let owner_uid = (state.owner_kind == bakasync_ws::realtime::state::OwnerKind::User)
            .then(|| state.owner_id.clone());
        state.room_id = new_slug.clone();
        state.permanent = true;
        state.updated_at = now_ms;
        rooms.insert(new_slug.clone(), state.clone());
        drop(rooms);
        if let Some(uid) = owner_uid {
            let mut index = self.owner_rooms.lock().expect("fake owner index lock");
            if let Some(set) = index.get_mut(&uid) {
                set.remove(&old_slug);
                set.insert(new_slug);
            }
        }
        Ok(bakasync_store::RenameOutcome::Renamed(state.into()))
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .values()
            .filter(|state| {
                state
                    .empty_since_ms
                    .is_some_and(|since| since <= empty_older_than_ms)
            })
            .cloned()
            .collect())
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_store::LiveRoomState for FakeMyRoomsBackend {
    type Error = String;

    async fn live_room_state(
        &self,
        slug: &str,
    ) -> Result<Option<bakasync_ws::realtime::state::RoomState>, Self::Error> {
        // The fake has no stale half: the stored states are the live ones.
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(slug)
            .cloned())
    }
}
