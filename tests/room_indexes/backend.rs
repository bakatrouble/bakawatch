//! Fake indexed backend for the `room_indexes` scenarios: rooms and the
//! `room:index` / owner sets live in memory; a SCAN-loop recorder proves
//! the listing paths never scan.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::support::kevy_store::KevyStore;

use bakasync_api::auth::accounts::{AccountStore, ClaimOutcome, NewAccount, StoredAccount};
use bakasync_api::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use bakasync_api::routes::rest::admin_store::AdminBackend;
use bakasync_ws::realtime::state::{OwnerKind, RoomState};

/// In-memory [`AdminBackend`] over the index sets; `scans` counts SCAN-loop calls.
#[derive(Debug, Clone, Default)]
pub(crate) struct FakeIndexedBackend {
    pub(crate) accounts: KevyStore,
    pub(crate) rooms: Arc<Mutex<HashMap<String, RoomState>>>,
    pub(crate) index: Arc<Mutex<HashSet<String>>>,
    pub(crate) owner_rooms: Arc<Mutex<HashMap<String, HashSet<String>>>>,
    pub(crate) scans: Arc<Mutex<usize>>,
}

impl FakeIndexedBackend {
    /// Room put mirroring the claim: state, `room:index`, owner member for users.
    pub(crate) fn put_room(&self, state: &RoomState) {
        self.rooms
            .lock()
            .unwrap()
            .insert(state.room_id.clone(), state.clone());
        self.index.lock().unwrap().insert(state.room_id.clone());
        if state.owner_kind == OwnerKind::User {
            self.owner_rooms
                .lock()
                .unwrap()
                .entry(state.owner_id.clone())
                .or_default()
                .insert(state.room_id.clone());
        }
    }

    pub(crate) fn scan_count(&self) -> usize {
        *self.scans.lock().unwrap()
    }

    /// Unindexed-listings SCAN loop; tests prove it is never called.
    pub(crate) fn scan_keys(&self, _pattern: &str) -> Vec<String> {
        *self.scans.lock().unwrap() += 1;
        Vec::new()
    }
}

impl AccountStore for FakeIndexedBackend {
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

impl OidcStore for FakeIndexedBackend {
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
impl AdminBackend for FakeIndexedBackend {
    // Same shape as the `Store` impl: the index, then one batched read.
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        let mut uids = self
            .accounts
            .set_members(bakasync_store::valkey::keys::user_index());
        uids.sort();
        let mut rows = Vec::new();
        for uid in uids {
            if let Some(row) = self.accounts.load_account(&uid).await? {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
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

    async fn list_room_states(&self) -> Result<Vec<RoomState>, Self::Error> {
        let ids: Vec<String> = self.index.lock().unwrap().iter().cloned().collect();
        let rooms = self.rooms.lock().unwrap();
        Ok(ids.iter().filter_map(|id| rooms.get(id)).cloned().collect())
    }

    async fn list_owned_room_states(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        let ids: Vec<String> = self
            .owner_rooms
            .lock()
            .unwrap()
            .get(uid)
            .map_or_default(|set| set.iter().cloned().collect());
        let rooms = self.rooms.lock().unwrap();
        Ok(ids
            .iter()
            .filter_map(|id| rooms.get(id))
            .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == uid)
            .cloned()
            .collect())
    }
}
