//! In-memory `MyRoomsState` backend for handler tests (SYNC-167): accounts
//! delegate to [`KevyStore`]; rooms live in maps that double as the live
//! state (no stale half here), with an owner index mirroring production.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tower_sessions::{MemoryStore, Session};

use super::{MyRoomsState, list_my_rooms};
use crate::api::rest::admin_store::AdminBackend;
use crate::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
};
use crate::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use crate::auth::sessions::{login_session, test_session};
use crate::test_support::KevyStore;
use serde_json::Value;

/// In-memory [`AdminBackend`]: accounts delegate to
/// [`KevyStore`]; rooms live in the in-process test backend.
#[derive(Debug, Clone, Default)]
pub(crate) struct FakeMyRoomsBackend {
    pub(crate) accounts: KevyStore,
    rooms: Arc<Mutex<HashMap<String, crate::realtime::state::RoomState>>>,
    owner_rooms: Arc<Mutex<HashMap<String, std::collections::HashSet<String>>>>,
}

impl FakeMyRoomsBackend {
    pub(crate) fn put_room(&self, state: &crate::realtime::state::RoomState) {
        self.rooms
            .lock()
            .expect("fake rooms lock")
            .insert(state.room_id.clone(), state.clone());
        if state.owner_kind == crate::realtime::state::OwnerKind::User {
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
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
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
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        // Mirrors the production path: the owner index set, then only
        // those states in one pass.
        let ids: Vec<String> = self
            .owner_rooms
            .lock()
            .expect("fake owner index lock")
            .get(uid)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        let rooms = self.rooms.lock().expect("fake rooms lock");
        let is_owned = |saved: &&crate::realtime::state::RoomState| {
            saved.owner_kind == crate::realtime::state::OwnerKind::User && saved.owner_id == uid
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
impl crate::storage::AccountRepo for FakeMyRoomsBackend {
    type Error = String;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        register_account(self, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        crate::auth::accounts::find_account_by_name(self, username).await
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
            &crate::storage::valkey::keys::user(uid),
            "password_hash",
            hash,
        );
        Ok(())
    }

    async fn set_display_name(&self, uid: &str, name: Option<&str>) -> Result<(), Self::Error> {
        self.accounts.hset(
            &crate::storage::valkey::keys::user(uid),
            "displayName",
            name.unwrap_or(""),
        );
        Ok(())
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        crate::storage::AccountRepo::delete_account(&self.accounts, uid).await
    }
}

impl crate::storage::RoomRegistry for FakeMyRoomsBackend {
    type Error = String;

    async fn register_room(
        &self,
        reg: crate::storage::RoomRegistration<'_>,
    ) -> Result<Option<crate::realtime::state::RoomState>, Self::Error> {
        let slug = reg.slug.trim().to_lowercase();
        if slug.is_empty() || slug.len() > 128 {
            return Ok(None);
        }
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        if rooms.contains_key(&slug) {
            return Ok(None);
        }
        let mut state = crate::realtime::state::create_room_state(
            &slug,
            reg.owner_id,
            reg.owner_kind,
            reg.now_ms,
        );
        state.permanent = reg.permanent;
        state.display_name = reg.display_name.map(str::to_owned);
        rooms.insert(slug.clone(), state.clone());
        drop(rooms);
        if reg.owner_kind == crate::realtime::state::OwnerKind::User {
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
    ) -> Result<Option<crate::realtime::state::RoomState>, Self::Error> {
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
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        AdminBackend::list_owned_room_states(self, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        let owner = self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(room_id)
            .filter(|state| state.owner_kind == crate::realtime::state::OwnerKind::User)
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
    ) -> Result<crate::storage::RenameOutcome, Self::Error> {
        let old_slug = old_slug.trim().to_lowercase();
        let new_slug = new_slug.trim().to_lowercase();
        if old_slug.is_empty() {
            return Ok(crate::storage::RenameOutcome::NotFound);
        }
        if new_slug.is_empty() {
            return Ok(crate::storage::RenameOutcome::Taken);
        }
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        if old_slug == new_slug {
            let state = rooms.get(&old_slug).cloned();
            return Ok(match state {
                Some(state) => crate::storage::RenameOutcome::Renamed(state.into()),
                None => crate::storage::RenameOutcome::NotFound,
            });
        }
        if !rooms.contains_key(&old_slug) {
            return Ok(crate::storage::RenameOutcome::NotFound);
        }
        if rooms.contains_key(&new_slug) {
            return Ok(crate::storage::RenameOutcome::Taken);
        }
        let mut state = rooms.remove(&old_slug).expect("room exists");
        let owner_uid = (state.owner_kind == crate::realtime::state::OwnerKind::User)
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
        Ok(crate::storage::RenameOutcome::Renamed(state.into()))
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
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

impl crate::storage::LiveRoomState for FakeMyRoomsBackend {
    type Error = String;

    async fn live_room_state(
        &self,
        slug: &str,
    ) -> Result<Option<crate::realtime::state::RoomState>, Self::Error> {
        // The fake has no stale half: the stored states are the live ones.
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(slug)
            .cloned())
    }
}

pub(crate) async fn account_in(backend: &FakeMyRoomsBackend, username: &str) -> (Session, String) {
    let uid = match register_account(backend, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (session, uid)
}

pub(crate) async fn call(
    backend: FakeMyRoomsBackend,
    session: Session,
) -> (axum::http::StatusCode, Value) {
    let state = MyRoomsState::new(backend);
    let response = list_my_rooms(axum::extract::State(state), session).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).expect("json body"))
}
