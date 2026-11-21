//! Set-index listings over the in-process [`KevyStore`] plus a SCAN-loop
//! recorder the listing paths must never call (counter stays zero).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

mod support;

use bakasync_api::routes::rest::admin_store::AdminBackend;
use bakasync_api::auth::accounts::{AccountStore, ClaimOutcome, NewAccount, RegisterOutcome};
use bakasync_api::auth::accounts::{StoredAccount, new_uid, register_account};
use bakasync_api::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use bakasync_store::valkey::keys;
use bakasync_ws::realtime::admission::{Caller, SiteRole};
use bakasync_ws::realtime::delete::{DeleteOutcome, delete_room};
use bakasync_ws::realtime::delete_store::DeleteStore;
use bakasync_ws::realtime::state::{OwnerKind, RoomState, create_room_state};
use support::kevy_store::KevyStore;

/// In-memory [`AdminBackend`] over the index sets; `scans` counts SCAN-loop calls.
#[derive(Debug, Clone, Default)]
struct FakeIndexedBackend {
    accounts: KevyStore,
    rooms: Arc<Mutex<HashMap<String, RoomState>>>,
    index: Arc<Mutex<HashSet<String>>>,
    owner_rooms: Arc<Mutex<HashMap<String, HashSet<String>>>>,
    scans: Arc<Mutex<usize>>,
}

impl FakeIndexedBackend {
    /// Room put mirroring the claim: state, `room:index`, owner member for users.
    fn put_room(&self, state: &RoomState) {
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

    fn scan_count(&self) -> usize {
        *self.scans.lock().unwrap()
    }

    /// Unindexed-listings SCAN loop; tests prove it is never called.
    fn scan_keys(&self, _pattern: &str) -> Vec<String> {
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
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        let rooms = self.rooms.lock().unwrap();
        Ok(ids
            .iter()
            .filter_map(|id| rooms.get(id))
            .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == uid)
            .cloned()
            .collect())
    }
}

#[tokio::test]
async fn account_list_comes_from_the_index_without_scan() {
    let backend = FakeIndexedBackend::default();
    for name in ["Zed", "amy"] {
        assert!(matches!(
            register_account(&backend, name, "hash").await.unwrap(),
            RegisterOutcome::Created { .. }
        ));
    }
    let uid = new_uid();
    backend
        .accounts
        .claim_oidc_account(NewOidcAccount {
            name_key: "user:name:moe",
            user_key: &format!("user:{uid}"),
            identities_key: &format!("user:{uid}:identities"),
            provider: "oidc",
            subject: "sub-1",
            uid: &uid,
            username: "Moe",
            created_at: "0",
        })
        .await
        .unwrap();
    let rows = backend.list_accounts().await.unwrap();
    let names: Vec<&str> = rows.iter().map(|row| row.username.as_str()).collect();
    assert_eq!(names, vec!["amy", "Moe", "Zed"]);
    assert_eq!(
        backend
            .accounts
            .set_members(bakasync_store::valkey::keys::user_index())
            .len(),
        3
    );
    assert_eq!(backend.scan_count(), 0, "account listing must not SCAN");
    // The recorder works: a scan would have been counted.
    let probe = FakeIndexedBackend::default();
    assert!(probe.scan_keys("user:name:*").is_empty());
    assert_eq!(probe.scan_count(), 1);
}

#[tokio::test]
async fn owned_rooms_come_from_the_owner_index() {
    let backend = FakeIndexedBackend::default();
    backend.put_room(&create_room_state("r1", "u1", OwnerKind::User, 1000));
    backend.put_room(&create_room_state("r4", "u1", OwnerKind::User, 4000));
    backend.put_room(&create_room_state("r2", "u2", OwnerKind::User, 2000));
    backend.put_room(&create_room_state("r3", "u1", OwnerKind::Anonymous, 3000));
    // Stale member with no state behind it: skipped.
    {
        let mut members = backend.owner_rooms.lock().unwrap();
        members
            .entry("u1".to_owned())
            .or_default()
            .insert("gone-room".to_owned());
    }
    assert!(backend.owner_rooms.lock().unwrap()["u1"].contains("r1"));

    let mut mine: Vec<String> = backend
        .list_owned_room_states("u1")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    mine.sort();
    assert_eq!(mine, vec!["r1", "r4"]);
    let theirs: Vec<String> = backend
        .list_owned_room_states("u2")
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    assert_eq!(theirs, vec!["r2"]);
    assert!(
        backend
            .list_owned_room_states("nobody")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(backend.scan_count(), 0, "owner listing must not SCAN");
}

#[tokio::test]
async fn room_list_reads_the_index_and_skips_ghosts() {
    let backend = FakeIndexedBackend::default();
    backend.put_room(&create_room_state("r1", "u1", OwnerKind::User, 1000));
    backend.index.lock().unwrap().insert("gone-room".to_owned());
    let mut ids: Vec<String> = backend
        .list_room_states()
        .await
        .unwrap()
        .iter()
        .map(|s| s.room_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, vec!["r1"]);
    assert_eq!(backend.scan_count(), 0, "room listing must not SCAN");
}

#[tokio::test]
async fn delete_clears_the_room_and_its_owner_index_member() {
    /// Minimal [`DeleteStore`] mirroring the production Lua (owner set only when passed).
    #[derive(Debug, Clone, Default)]
    struct FakeOwnerDelete {
        strings: Arc<Mutex<HashMap<String, String>>>,
        sets: Arc<Mutex<HashMap<String, HashSet<String>>>>,
    }

    impl FakeOwnerDelete {
        fn put_room(&self, state: &RoomState) {
            let mut strings = self.strings.lock().unwrap();
            let mut sets = self.sets.lock().unwrap();
            strings.insert(
                keys::room_state(&state.room_id),
                serde_json::to_string(state).unwrap(),
            );
            sets.entry(keys::room_index().to_owned())
                .or_default()
                .insert(state.room_id.clone());
            if state.owner_kind == OwnerKind::User {
                sets.entry(keys::user_rooms(&state.owner_id))
                    .or_default()
                    .insert(state.room_id.clone());
            }
        }

        fn indexed(&self, set_key: &str, room_id: &str) -> bool {
            self.sets
                .lock()
                .unwrap()
                .get(set_key)
                .is_some_and(|m| m.contains(room_id))
        }
    }

    impl DeleteStore for FakeOwnerDelete {
        type Error = std::convert::Infallible;

        async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
            let key = keys::room_state(room_id);
            let strings = self.strings.lock().unwrap();
            Ok(strings
                .get(&key)
                .map(|json| serde_json::from_str(json).unwrap()))
        }

        async fn identity_matches(&self, _: &str, _: &str, _: &str) -> Result<bool, Self::Error> {
            Ok(false)
        }

        async fn smembers(&self, key: &str) -> Result<Vec<String>, Self::Error> {
            let sets = self.sets.lock().unwrap();
            Ok(sets
                .get(key)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default())
        }

        async fn get_raw(&self, key: &str) -> Result<Option<String>, Self::Error> {
            Ok(self.strings.lock().unwrap().get(key).cloned())
        }

        async fn take_room_previews(&self, _: &str) -> Result<Vec<String>, Self::Error> {
            Ok(Vec::new())
        }

        async fn take_room_media(&self, _: &str) -> Result<Vec<String>, Self::Error> {
            Ok(Vec::new())
        }

        async fn delete_keys(&self, room_keys: &[String]) -> Result<(), Self::Error> {
            let mut strings = self.strings.lock().unwrap();
            let mut sets = self.sets.lock().unwrap();
            for key in room_keys {
                strings.remove(key);
                sets.remove(key);
            }
            Ok(())
        }

        async fn remove_from_index(
            &self,
            room_id: &str,
            owner: Option<&str>,
        ) -> Result<(), Self::Error> {
            let mut sets = self.sets.lock().unwrap();
            if let Some(members) = sets.get_mut(keys::room_index()) {
                members.remove(room_id);
            }
            if let Some(uid) = owner {
                let owner_key = keys::user_rooms(uid);
                if let Some(members) = sets.get_mut(owner_key.as_str()) {
                    members.remove(room_id);
                }
            }
            Ok(())
        }

        async fn remove_from_pending(&self, _: &str) -> Result<(), Self::Error> {
            Ok(())
        }

        async fn append_audit(&self, _: &str) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    impl bakasync_store::RoomRegistry for FakeOwnerDelete {
        type Error = std::convert::Infallible;

        async fn register_room(
            &self,
            reg: bakasync_store::RoomRegistration<'_>,
        ) -> Result<Option<RoomState>, Self::Error> {
            let state = create_room_state(reg.slug, reg.owner_id, reg.owner_kind, reg.now_ms);
            self.put_room(&state);
            Ok(Some(state))
        }

        async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
            self.load_state(slug).await
        }

        async fn list_owned_rooms(&self, _: &str) -> Result<Vec<RoomState>, Self::Error> {
            Ok(Vec::new())
        }

        async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
            let mut strings = self.strings.lock().unwrap();
            strings.remove(&keys::room_state(room_id));
            Ok(())
        }

        async fn rename_room(
            &self,
            old_slug: &str,
            new_slug: &str,
            now_ms: i64,
        ) -> Result<bakasync_store::RenameOutcome, Self::Error> {
            use bakasync_store::RenameOutcome;
            let old_slug = old_slug.trim().to_lowercase();
            let new_slug = new_slug.trim().to_lowercase();
            if old_slug.is_empty() {
                return Ok(RenameOutcome::NotFound);
            }
            if new_slug.is_empty() {
                return Ok(RenameOutcome::Taken);
            }
            if old_slug == new_slug {
                return Ok(match self.load_state(&old_slug).await? {
                    Some(state) => RenameOutcome::Renamed(state.into()),
                    None => RenameOutcome::NotFound,
                });
            }
            let mut strings = self.strings.lock().unwrap();
            if !strings.contains_key(&keys::room_state(&old_slug)) {
                return Ok(RenameOutcome::NotFound);
            }
            if strings.contains_key(&keys::room_state(&new_slug)) {
                return Ok(RenameOutcome::Taken);
            }
            let mut state: RoomState = serde_json::from_str(
                strings
                    .remove(&keys::room_state(&old_slug))
                    .expect("old state exists")
                    .as_str(),
            )
            .unwrap();
            state.room_id = new_slug.clone();
            state.permanent = true;
            state.updated_at = now_ms;
            strings.insert(
                keys::room_state(&new_slug),
                serde_json::to_string(&state).unwrap(),
            );
            drop(strings);
            let mut sets = self.sets.lock().unwrap();
            if let Some(members) = sets.get_mut(keys::room_index()) {
                members.remove(&old_slug);
                members.insert(new_slug.clone());
            }
            if state.owner_kind == OwnerKind::User
                && let Some(members) = sets.get_mut(keys::user_rooms(&state.owner_id).as_str())
            {
                members.remove(&old_slug);
                members.insert(new_slug);
            }
            Ok(RenameOutcome::Renamed(state.into()))
        }

        async fn sweep_candidates(&self, _: i64) -> Result<Vec<RoomState>, Self::Error> {
            Ok(Vec::new())
        }
    }

    impl bakasync_store::AuditLog for FakeOwnerDelete {
        type Error = std::convert::Infallible;

        async fn append_audit(&self, _: &str) -> Result<(), Self::Error> {
            Ok(())
        }

        async fn list_audit(&self, _: usize, _: usize) -> Result<Vec<String>, Self::Error> {
            Ok(Vec::new())
        }
    }

    let store = FakeOwnerDelete::default();
    store.put_room(&create_room_state("r1", "u1", OwnerKind::User, 1000));
    store.put_room(&create_room_state("r2", "u1", OwnerKind::User, 2000));
    store.put_room(&create_room_state("r3", "a9", OwnerKind::Anonymous, 3000));
    assert!(store.indexed(&keys::user_rooms("u1"), "r1"));
    assert!(
        !store.indexed(&keys::user_rooms("a9"), "r3"),
        "anonymous rooms are never indexed"
    );

    let actor = Caller::Account {
        user_id: "u1".to_owned(),
        site_role: SiteRole::User,
    };
    assert_eq!(
        delete_room(&store, &store, "r1", &actor).await.unwrap(),
        DeleteOutcome::Deleted
    );
    assert!(!store.indexed(keys::room_index(), "r1"));
    assert!(
        !store.indexed(&keys::user_rooms("u1"), "r1"),
        "delete removes the owner member"
    );
    assert!(
        store.indexed(&keys::user_rooms("u1"), "r2"),
        "other rooms of the owner stay"
    );
}
