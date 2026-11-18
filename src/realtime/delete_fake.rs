//! In-memory [`DeleteStore`](super::delete_store::DeleteStore) for tests:
//! no Valkey. Clone shares state. Audit entries are kept verbatim.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use super::delete_store::DeleteStore;
use super::playlist_preview::PreviewStore;
use super::state::RoomState;
use crate::store::keys;

/// In-memory [`DeleteStore`] for tests: no Valkey. Clone shares state.
/// Audit entries are kept verbatim for assertions.
#[derive(Debug, Clone, Default)]
pub struct FakeDeleteStore {
    inner: Arc<Mutex<FakeDeleteInner>>,
}

#[derive(Debug, Default)]
struct FakeDeleteInner {
    strings: HashMap<String, String>,
    identities: HashMap<String, HashMap<String, String>>,
    sets: HashMap<String, HashSet<String>>,
    audit: Vec<String>,
}

impl FakeDeleteStore {
    /// Persist a room: state JSON plus the `room:index` entry, plus the
    /// `user:{uid}:rooms` owner entry when user-owned (mirrors the claim
    /// Lua script; anonymous-owned rooms are never indexed).
    pub fn put_room(&self, state: &RoomState) {
        let mut guard = self.inner.lock().expect("fake delete lock");
        guard.strings.insert(
            keys::room_state(&state.room_id),
            serde_json::to_string(state).expect("room state serializes"),
        );
        guard
            .sets
            .entry(keys::room_index().to_owned())
            .or_default()
            .insert(state.room_id.clone());
        if state.owner_kind == super::state::OwnerKind::User {
            guard
                .sets
                .entry(keys::user_rooms(&state.owner_id))
                .or_default()
                .insert(state.room_id.clone());
        }
    }

    /// Store the argon2id hash of an anonymous secret.
    pub fn put_secret(&self, room_id: &str, user_id: &str, secret: &str) {
        self.inner
            .lock()
            .expect("fake delete lock")
            .identities
            .entry(keys::room_identity(room_id))
            .or_default()
            .insert(user_id.to_owned(), super::identity::hash_secret(secret));
    }

    /// Store a raw string key (presence marker, media meta, preview).
    pub fn put_raw(&self, key: &str, value: &str) {
        self.inner
            .lock()
            .expect("fake delete lock")
            .strings
            .insert(key.to_owned(), value.to_owned());
    }

    /// Store a preview the way [`crate::realtime::playlist_preview::save_preview`]
    /// does: the preview JSON plus the room-index member.
    pub fn put_preview(&self, room_id: &str, preview_id: &str, value: &str) {
        let mut guard = self.inner.lock().expect("fake delete lock");
        guard
            .strings
            .insert(keys::playlist_preview(preview_id), value.to_owned());
        guard
            .sets
            .entry(keys::playlist_room_previews(room_id))
            .or_default()
            .insert(preview_id.to_owned());
    }

    /// Store local media the way the media write path does: the meta JSON,
    /// the owner's set member, the room-index member, and `starts` block
    /// entries plus the block index.
    pub fn put_local_media(
        &self,
        room_id: &str,
        owner_id: &str,
        media_id: &str,
        block_starts: &[u64],
    ) {
        let mut guard = self.inner.lock().expect("fake delete lock");
        guard.strings.insert(
            keys::local_media(media_id),
            format!(r#"{{"id":{media_id:?},"roomId":{room_id:?},"ownerUserId":{owner_id:?}}}"#),
        );
        guard
            .sets
            .entry(keys::local_media_room_owner(room_id, owner_id))
            .or_default()
            .insert(media_id.to_owned());
        guard
            .sets
            .entry(keys::local_media_room_ids(room_id))
            .or_default()
            .insert(media_id.to_owned());
        let mut starts = std::collections::HashSet::new();
        for start in block_starts {
            guard
                .strings
                .insert(keys::local_media_block(media_id, *start), "Zg==".to_owned());
            starts.insert(start.to_string());
        }
        guard
            .sets
            .insert(keys::local_media_blocks(media_id), starts);
    }

    /// Preview ids indexed for `room_id` (sorted, for assertions).
    #[must_use]
    pub fn preview_index(&self, room_id: &str) -> Vec<String> {
        self.set_members(&keys::playlist_room_previews(room_id))
    }

    /// Media ids indexed for `room_id` (sorted, for assertions).
    #[must_use]
    pub fn media_index(&self, room_id: &str) -> Vec<String> {
        self.set_members(&keys::local_media_room_ids(room_id))
    }

    /// Members of any SET key (sorted, for assertions).
    #[must_use]
    pub fn set_members(&self, key: &str) -> Vec<String> {
        let mut members: Vec<String> = self
            .inner
            .lock()
            .expect("fake delete lock")
            .sets
            .get(key)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        members.sort();
        members
    }

    /// Store a SET key (owner sets, block index).
    pub fn put_set(&self, key: &str, members: &[&str]) {
        self.inner.lock().expect("fake delete lock").sets.insert(
            key.to_owned(),
            members.iter().map(ToString::to_string).collect(),
        );
    }

    /// Whether a key is still present (strings, identity hashes, sets).
    #[must_use]
    pub fn has_key(&self, key: &str) -> bool {
        let guard = self.inner.lock().expect("fake delete lock");
        guard.strings.contains_key(key)
            || guard.identities.contains_key(key)
            || guard.sets.contains_key(key)
    }

    /// Whether the id is still in `room:index`.
    #[must_use]
    pub fn indexed(&self, room_id: &str) -> bool {
        self.indexed_in(keys::room_index(), room_id)
    }

    /// Whether `room_id` is still in the owner's `user:{uid}:rooms` set.
    #[must_use]
    pub fn owner_indexed(&self, uid: &str, room_id: &str) -> bool {
        self.indexed_in(&keys::user_rooms(uid), room_id)
    }

    fn indexed_in(&self, set_key: &str, room_id: &str) -> bool {
        self.inner
            .lock()
            .expect("fake delete lock")
            .sets
            .get(set_key)
            .is_some_and(|members| members.contains(room_id))
    }

    /// Raw `audit:admin` entries appended so far, in order.
    #[must_use]
    pub fn audit_entries(&self) -> Vec<String> {
        self.inner.lock().expect("fake delete lock").audit.clone()
    }
}

impl DeleteStore for FakeDeleteStore {
    type Error = std::convert::Infallible;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        Ok(self
            .inner
            .lock()
            .expect("fake delete lock")
            .strings
            .get(&keys::room_state(room_id))
            .map(|json| serde_json::from_str(json).expect("fake room state parses"))
            .clone())
    }

    async fn identity_matches(
        &self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> Result<bool, Self::Error> {
        Ok(self
            .inner
            .lock()
            .expect("fake delete lock")
            .identities
            .get(&keys::room_identity(room_id))
            .and_then(|users| users.get(user_id))
            .is_some_and(|hash| super::identity::verify_secret(secret, hash)))
    }

    async fn smembers(&self, key: &str) -> Result<Vec<String>, Self::Error> {
        let mut members: Vec<String> = self
            .inner
            .lock()
            .expect("fake delete lock")
            .sets
            .get(key)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        members.sort();
        Ok(members)
    }

    async fn get_raw(&self, key: &str) -> Result<Option<String>, Self::Error> {
        Ok(self
            .inner
            .lock()
            .expect("fake delete lock")
            .strings
            .get(key)
            .cloned())
    }

    async fn take_room_previews(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        let mut guard = self.inner.lock().expect("fake delete lock");
        let index_key = keys::playlist_room_previews(room_id);
        let mut ids: Vec<String> = guard
            .sets
            .remove(&index_key)
            .map(|set| set.into_iter().collect())
            .unwrap_or_default();
        ids.sort();
        for id in &ids {
            guard.strings.remove(&keys::playlist_preview(id));
        }
        Ok(ids)
    }

    async fn take_room_media(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        let mut guard = self.inner.lock().expect("fake delete lock");
        let ids_key = keys::local_media_room_ids(room_id);
        let mut ids: Vec<String> = guard
            .sets
            .remove(&ids_key)
            .map(|set| set.into_iter().collect())
            .unwrap_or_default();
        ids.sort();
        for id in &ids {
            guard.strings.remove(&keys::local_media(id));
            if let Some(starts) = guard.sets.remove(&keys::local_media_blocks(id)) {
                for start in starts {
                    guard
                        .strings
                        .remove(&keys::local_media_block(id, start.parse().unwrap_or(0)));
                }
            }
        }
        let owner_prefix = format!("media:local:room:{room_id}:owner:");
        let owner_keys: Vec<String> = guard
            .sets
            .keys()
            .filter(|key| key.starts_with(&owner_prefix))
            .cloned()
            .collect();
        for key in owner_keys {
            let drop_key = guard
                .sets
                .get(&key)
                .is_some_and(|members| members.iter().all(|id| ids.contains(id)));
            if drop_key {
                guard.sets.remove(&key);
            }
        }
        Ok(ids)
    }

    async fn delete_keys(&self, room_keys: &[String]) -> Result<(), Self::Error> {
        let mut guard = self.inner.lock().expect("fake delete lock");
        for key in room_keys {
            guard.strings.remove(key);
            guard.identities.remove(key);
            guard.sets.remove(key);
        }
        Ok(())
    }

    async fn remove_from_index(
        &self,
        room_id: &str,
        owner: Option<&str>,
    ) -> Result<(), Self::Error> {
        // Mirrors the production Lua: `room:index` plus the owner's
        // `user:{uid}:rooms` set when the owner is given.
        let mut guard = self.inner.lock().expect("fake delete lock");
        if let Some(members) = guard.sets.get_mut(keys::room_index()) {
            members.remove(room_id);
        }
        if let Some(uid) = owner {
            let owner_key = keys::user_rooms(uid);
            if let Some(members) = guard.sets.get_mut(owner_key.as_str()) {
                members.remove(room_id);
            }
        }
        Ok(())
    }

    async fn remove_from_pending(&self, room_id: &str) -> Result<(), Self::Error> {
        self.inner
            .lock()
            .expect("fake delete lock")
            .sets
            .get_mut(keys::room_pending_prunes())
            .map(|members| members.remove(room_id));
        Ok(())
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        self.inner
            .lock()
            .expect("fake delete lock")
            .audit
            .push(entry_json.to_owned());
        Ok(())
    }
}

#[async_trait]
impl PreviewStore for FakeDeleteStore {
    async fn put_preview(
        &self,
        key: String,
        value: String,
        _ttl_secs: u64,
        room_id: &str,
        preview_id: &str,
    ) -> Result<(), String> {
        debug_assert_eq!(key, keys::playlist_preview(preview_id));
        self.put_preview(room_id, preview_id, &value);
        Ok(())
    }

    async fn get_preview(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self
            .inner
            .lock()
            .expect("fake delete lock")
            .strings
            .get(key)
            .cloned())
    }
}
