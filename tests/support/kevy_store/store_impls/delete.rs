//! Delete and playlist-preview stores over
//! [`KevyStore`](super::super::KevyStore).

use super::*;
use async_trait::async_trait;
use bakasync_store::valkey::ops::{SAVE_PREVIEW_SCRIPT, SWEEP_MEDIA_SCRIPT, SWEEP_PREVIEWS_SCRIPT};
use bakasync_ws::realtime::delete_store::DeleteStore;
use bakasync_ws::realtime::identity::verify_secret;
use bakasync_ws::realtime::playlist_preview::PreviewStore;

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl DeleteStore for KevyStore {
    type Error = String;
    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, String> {
        self.get(&keys::room_state(room_id))
            .map(|json| serde_json::from_str(&json).map_err(|_| "corrupt room state".to_owned()))
            .transpose()
    }
    async fn identity_matches(
        &self,
        room_id: &str,
        uid: &str,
        secret: &str,
    ) -> Result<bool, String> {
        let hash = self.hget(&keys::room_identity(room_id), uid);
        Ok(hash.is_some_and(|hash| verify_secret(secret, &hash)))
    }
    async fn smembers(&self, key: &str) -> Result<Vec<String>, String> {
        Ok(self.set_members(key))
    }
    async fn get_raw(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }
    async fn take_room_previews(&self, room_id: &str) -> Result<Vec<String>, String> {
        let index_key = keys::playlist_room_previews(room_id);
        cv(self.eval(SWEEP_PREVIEWS_SCRIPT, &[index_key.as_str()], &[]))
    }
    async fn take_room_media(&self, room_id: &str) -> Result<Vec<String>, String> {
        let ids_key = keys::local_media_room_ids(room_id);
        cv(self.eval(SWEEP_MEDIA_SCRIPT, &[ids_key.as_str()], &[room_id]))
    }
    async fn delete_keys(&self, room_keys: &[String]) -> Result<(), String> {
        for key in room_keys {
            self.del(key);
        }
        Ok(())
    }
    async fn remove_from_index(&self, room_id: &str, owner: Option<&str>) -> Result<(), String> {
        self.srem(keys::room_index(), room_id);
        if let Some(uid) = owner {
            self.srem(&keys::user_rooms(uid), room_id);
        }
        Ok(())
    }
    async fn remove_from_pending(&self, room_id: &str) -> Result<(), String> {
        self.cmd(&["ZREM", keys::room_pending_prunes(), room_id])?;
        Ok(())
    }
    async fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        self.append_audit(entry_json)
    }
}
#[async_trait]
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl PreviewStore for KevyStore {
    async fn put_preview(
        &self,
        key: String,
        value: String,
        ttl: u64,
        room: &str,
        pid: &str,
    ) -> Result<(), String> {
        let index_key = keys::playlist_room_previews(room);
        let ttl = ttl.to_string();
        cv::<i64>(self.eval(
            SAVE_PREVIEW_SCRIPT,
            &[key.as_str(), index_key.as_str()],
            &[value.as_str(), &ttl, pid],
        ))?;
        Ok(())
    }
    async fn get_preview(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }
}
