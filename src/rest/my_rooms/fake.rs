//! In-memory `MyRoomsState` backend for handler tests: accounts
//! delegate to [`KevyStore`]; rooms live in maps keyed by internal id with a
//! slug side-index (SYNC-186), doubling as the live state (no stale half).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tower_sessions::{MemoryStore, Session};

use super::kevy_store::KevyStore;
use super::{MyRoomsState, list_my_rooms};
use crate::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, register_account,
};
use crate::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use crate::auth::sessions::{login_session, test_session};
use crate::rest::admin_store::AdminBackend;
use serde_json::Value;

/// In-memory backend: accounts delegate to [`KevyStore`]; rooms live in the
/// in-process maps (id -> state, slug -> id).
#[derive(Debug, Clone, Default)]
pub(super) struct FakeMyRoomsBackend {
    pub(super) accounts: KevyStore,
    rooms: Arc<Mutex<HashMap<String, crate::realtime::state::RoomState>>>,
    slugs: Arc<Mutex<HashMap<String, String>>>,
}

impl FakeMyRoomsBackend {
    pub(super) fn put_room(&self, state: &crate::realtime::state::RoomState) {
        use crate::realtime::state::public_slug;
        let slug = public_slug(state).to_owned();
        self.rooms
            .lock()
            .expect("fake rooms lock")
            .insert(state.id.clone(), state.clone());
        self.slugs
            .lock()
            .expect("fake slug lock")
            .insert(slug, state.id.clone());
    }

    fn id_for_slug(&self, slug: &str) -> Option<String> {
        self.slugs
            .lock()
            .expect("fake slug lock")
            .get(slug)
            .cloned()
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
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .values()
            .filter(|saved| {
                saved.owner_kind == crate::realtime::state::OwnerKind::User && saved.owner_id == uid
            })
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
        if crate::realtime::slugs::normalize_custom_slug(&slug).is_err() {
            return Ok(None);
        }
        if self.id_for_slug(&slug).is_some() {
            return Ok(None);
        }
        let id = crate::auth::accounts::new_uid();
        let mut state = crate::realtime::state::create_room_state(
            &id,
            reg.owner_id,
            reg.owner_kind,
            reg.now_ms,
        );
        state.slug = slug.clone();
        state.permanent = reg.permanent;
        state.display_name = reg.display_name.map(str::to_owned);
        self.rooms
            .lock()
            .expect("fake rooms lock")
            .insert(id.clone(), state.clone());
        self.slugs.lock().expect("fake slug lock").insert(slug, id);
        Ok(Some(state))
    }

    async fn find_room(
        &self,
        slug: &str,
    ) -> Result<Option<crate::realtime::state::RoomState>, Self::Error> {
        let slug_norm = match crate::realtime::slugs::normalize_custom_slug(slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        let Some(id) = self.id_for_slug(&slug_norm) else {
            return Ok(None);
        };
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(&id)
            .cloned())
    }

    async fn list_owned_rooms(
        &self,
        uid: &str,
    ) -> Result<Vec<crate::realtime::state::RoomState>, Self::Error> {
        AdminBackend::list_owned_room_states(self, uid).await
    }

    async fn remove_room(&self, id: &str) -> Result<(), Self::Error> {
        let mut rooms = self.rooms.lock().expect("fake rooms lock");
        let slug = rooms.get(id).map(|s| {
            use crate::realtime::state::public_slug;
            public_slug(s).to_owned()
        });
        rooms.remove(id);
        drop(rooms);
        if let Some(slug) = slug {
            self.slugs.lock().expect("fake slug lock").remove(&slug);
        }
        Ok(())
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        _now_ms: i64,
    ) -> Result<crate::storage::RenameOutcome, Self::Error> {
        let old_slug = old_slug.trim().to_lowercase();
        let new_slug = new_slug.trim().to_lowercase();
        if old_slug.is_empty() || crate::realtime::slugs::normalize_custom_slug(&old_slug).is_err()
        {
            return Ok(crate::storage::RenameOutcome::NotFound);
        }
        if new_slug.is_empty() || crate::realtime::slugs::normalize_custom_slug(&new_slug).is_err()
        {
            return Ok(crate::storage::RenameOutcome::Taken);
        }
        if old_slug == new_slug {
            if self.id_for_slug(&old_slug).is_none() {
                return Ok(crate::storage::RenameOutcome::NotFound);
            }
            return Ok(crate::storage::RenameOutcome::Renamed);
        }
        let Some(id) = self.id_for_slug(&old_slug) else {
            return Ok(crate::storage::RenameOutcome::NotFound);
        };
        if self.id_for_slug(&new_slug).is_some() {
            return Ok(crate::storage::RenameOutcome::Taken);
        }
        self.slugs.lock().expect("fake slug lock").remove(&old_slug);
        self.slugs
            .lock()
            .expect("fake slug lock")
            .insert(new_slug.clone(), id.clone());
        if let Some(mut state) = self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(&id)
            .cloned()
        {
            state.slug = new_slug;
            state.permanent = true;
            self.rooms
                .lock()
                .expect("fake rooms lock")
                .insert(id, state);
        }
        Ok(crate::storage::RenameOutcome::Renamed)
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
        let slug_norm = match crate::realtime::slugs::normalize_custom_slug(slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        let Some(id) = self.id_for_slug(&slug_norm) else {
            return Ok(None);
        };
        Ok(self
            .rooms
            .lock()
            .expect("fake rooms lock")
            .get(&id)
            .cloned())
    }
}

pub(super) async fn account_in(backend: &FakeMyRoomsBackend, username: &str) -> (Session, String) {
    let uid = match register_account(backend, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(MemoryStore::default());
    login_session(&session, &uid).await.unwrap();
    (session, uid)
}

pub(super) async fn call(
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
