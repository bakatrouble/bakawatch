//! Delete clears the room state, the `room:index` member, and the owner's
//! `user:{uid}:rooms` member, with anonymous rooms never indexed.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use bakasync_store::valkey::keys;
use bakasync_ws::realtime::admission::{Caller, SiteRole};
use bakasync_ws::realtime::delete::{DeleteOutcome, delete_room};
use bakasync_ws::realtime::delete_store::DeleteStore;
use bakasync_ws::realtime::state::{OwnerKind, RoomState, create_room_state};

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
