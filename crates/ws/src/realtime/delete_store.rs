//! Store seam for room deletion (T25): [`DeleteStore`] plus the Valkey
//! implementation.
//!
//! [`DeleteStore`] covers batched deletes, set removals, and the
//! audit append behind one trait so [`super::delete::delete_room`] runs
//! unchanged against Valkey and the in-process test backend. The audit append reuses
//! the A06 writer (`audit:admin` RPUSH), not a second one.

use std::fmt::Debug;

use super::identity::verify_secret;
use super::state::RoomState;
use bakasync_store::valkey::{Store, keys};

/// Store seam for [`super::delete::delete_room`]: batched deletes,
/// set removals, and the audit append. Implemented for [`Store`]; tests use
/// the in-process test backend.
pub trait DeleteStore: Sync {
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
    /// Members of a SET key (empty when absent).
    fn smembers(&self, key: &str) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Raw string value, or `None` when absent.
    fn get_raw(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Atomically sweep one room's playlist previews: read the
    /// `playlist:room:{room}:previews` index, DEL each preview key and the
    /// index itself, and return the swept preview ids. No keyspace scan.
    fn take_room_previews(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Atomically sweep one room's local media: read the
    /// `media:local:room:{room}:ids` index, and for each id DEL its meta,
    /// its per-user owner entry, and its blocks (via
    /// `media:local:blocks:{id}`), then remove the index. Returns the swept
    /// media ids. One Lua script per room, so no partial state remains.
    fn take_room_media(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Delete keys; absent keys are ignored.
    fn delete_keys(
        &self,
        room_keys: &[String],
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Remove the id from `room:index` (frees the slug) and, when the
    /// owner is a user, from that owner's `user:{uid}:rooms` set.
    /// `None` (anonymous owners were never indexed) skips the owner set.
    fn remove_from_index(
        &self,
        room_id: &str,
        owner: Option<&str>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Remove the id from `room:pending-prunes`.
    fn remove_from_pending(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Append one JSON entry to `audit:admin` (the A06 writer for [`Store`]).
    fn append_audit(
        &self,
        entry_json: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Preview-sweep script, shared by [`Store`] and the in-process
/// `KevyStore` test backend: read the `playlist:room:{room}:previews`
/// index, `DEL` each preview key and the index, and return the swept ids.
#[doc(hidden)]
pub const SWEEP_PREVIEWS_SCRIPT: &str = r#"local ids = redis.call("SMEMBERS", KEYS[1])
for _, id in ipairs(ids) do
  redis.call("DEL", "playlist:preview:" .. id)
end
redis.call("DEL", KEYS[1])
return ids"#;

/// Media-sweep script, shared by [`Store`] and the in-process `KevyStore`
/// test backend: read the `media:local:room:{room}:ids` index, and for
/// each id `DEL` its meta, its per-user owner entry, and its blocks (via
/// `media:local:blocks:{id}`), then remove the index. Returns the swept
/// media ids. One script per room, so no partial state remains.
#[doc(hidden)]
pub const SWEEP_MEDIA_SCRIPT: &str = r#"local ids = redis.call("SMEMBERS", KEYS[1])
local owners = {}
for _, id in ipairs(ids) do
  local meta = redis.call("GET", "media:local:" .. id)
  if meta then
    local ok, obj = pcall(cjson.decode, meta)
    if ok and obj and obj.ownerUserId then
      owners["media:local:room:" .. ARGV[1] .. ":owner:" .. obj.ownerUserId] = true
    end
  end
  redis.call("DEL", "media:local:" .. id)
  local starts = redis.call("SMEMBERS", "media:local:blocks:" .. id)
  for _, s in ipairs(starts) do
    redis.call("DEL", "media:local:block:" .. id .. ":" .. s)
  end
  redis.call("DEL", "media:local:blocks:" .. id)
end
for okey, _ in pairs(owners) do
  redis.call("DEL", okey)
end
redis.call("DEL", KEYS[1])
return ids"#;

impl DeleteStore for Store {
    type Error = bakasync_store::valkey::StoreError;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        match self.get_room_state(room_id).await {
            Ok(state) => Ok(state),
            Err(crate::realtime::store::RoomStoreError::Store(err)) => Err(err),
            Err(crate::realtime::store::RoomStoreError::Json(_)) => {
                Err(bakasync_store::valkey::StoreError::from(
                    redis::RedisError::from((redis::ErrorKind::Client, "corrupt room state")),
                ))
            }
        }
    }

    async fn identity_matches(
        &self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> Result<bool, Self::Error> {
        Ok(self
            .hget(&keys::room_identity(room_id), user_id)
            .await?
            .is_some_and(|hash| verify_secret(secret, &hash)))
    }

    async fn smembers(&self, key: &str) -> Result<Vec<String>, Self::Error> {
        self.smembers(key).await
    }

    async fn get_raw(&self, key: &str) -> Result<Option<String>, Self::Error> {
        self.get(key).await
    }

    async fn take_room_previews(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        let index_key = keys::playlist_room_previews(room_id);
        self.eval(SWEEP_PREVIEWS_SCRIPT, &[index_key.as_str()], &[])
            .await
    }

    async fn take_room_media(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        let ids_key = keys::local_media_room_ids(room_id);
        self.eval(SWEEP_MEDIA_SCRIPT, &[ids_key.as_str()], &[room_id])
            .await
    }

    async fn delete_keys(&self, room_keys: &[String]) -> Result<(), Self::Error> {
        for key in room_keys {
            self.del(key).await?;
        }
        Ok(())
    }

    async fn remove_from_index(
        &self,
        room_id: &str,
        owner: Option<&str>,
    ) -> Result<(), Self::Error> {
        // `room:index` plus the owner's `user:{uid}:rooms` set when the
        // owner is a user. The delete flow passes the owner it already
        // loaded for the ownership check, so no keyspace scan is needed.
        const SREM: &str = r#"redis.call('SREM', KEYS[1], ARGV[1])
if #KEYS > 1 then redis.call('SREM', KEYS[2], ARGV[1]) end
return 1"#;
        let index = keys::room_index();
        let owner_key = owner.map(keys::user_rooms);
        let key_refs: Vec<&str> = match &owner_key {
            Some(key) => vec![index, key.as_str()],
            None => vec![index],
        };
        self.eval::<i64>(SREM, &key_refs, &[room_id])
            .await
            .map(|_| ())
    }

    async fn remove_from_pending(&self, room_id: &str) -> Result<(), Self::Error> {
        const ZREM: &str = r#"return redis.call('ZREM', KEYS[1], ARGV[1])"#;
        self.eval::<i64>(ZREM, &[keys::room_pending_prunes()], &[room_id])
            .await
            .map(|_| ())
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        bakasync_store::cli_admin::AdminStore::append_audit(self, entry_json).await
    }
}

#[cfg(test)]
mod live_tests {
    use super::super::delete::{DeleteOutcome, delete_room};
    use super::super::state::{OwnerKind, create_room_state};
    use super::*;
    use crate::realtime::admission::{Caller, SiteRole};

    async fn live_room(store: &Store, tag: &str, stamp: u128) -> String {
        let room = format!("t25-{tag}-{stamp}");
        let state = create_room_state(&room, "owner-1", OwnerKind::User, 1_700_000_000_000);
        store.put_room_state(&state).await.expect("put state");
        store
            .eval::<i64>(
                r#"return redis.call('SADD', KEYS[1], ARGV[1])"#,
                &[keys::room_index()],
                &[room.as_str()],
            )
            .await
            .expect("index room");
        room
    }

    fn live_admin() -> Caller {
        Caller::Account {
            user_id: "admin-1".to_owned(),
            site_role: SiteRole::Admin,
        }
    }

    async fn live_exists(store: &Store, key: &str) -> bool {
        store
            .eval::<i64>(r#"return redis.call('EXISTS', KEYS[1])"#, &[key], &[])
            .await
            .expect("exists")
            == 1
    }

    /// Live-Valkey preview sweep: indexed previews of the deleted room go
    /// away, the other room's preview and index member survive. Ignored by
    /// default; run with e.g.:
    /// `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test -- --ignored`
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_delete_room_sweeps_indexed_previews() {
        use super::super::playlist_preview::{PreviewRecord, save_preview};

        let url = std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
        let store = Store::connect(&url).await.expect("connect to Valkey");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let room_a = live_room(&store, "pv-a", stamp).await;
        let room_b = live_room(&store, "pv-b", stamp).await;

        for (room, pid) in [(&room_a, "pv-a"), (&room_b, "pv-b")] {
            save_preview(
                &store,
                &PreviewRecord {
                    preview_id: format!("{pid}-{stamp}"),
                    room_id: room.clone(),
                    caller_id: "owner-1".to_owned(),
                    entries: vec![],
                    truncated: false,
                },
            )
            .await
            .expect("save preview");
        }
        assert_eq!(
            delete_room(&store, &store, &room_a, &live_admin())
                .await
                .expect("delete"),
            DeleteOutcome::Deleted
        );
        assert!(!live_exists(&store, &keys::playlist_preview(&format!("pv-a-{stamp}"))).await);
        assert!(live_exists(&store, &keys::playlist_preview(&format!("pv-b-{stamp}"))).await);
        assert!(
            store
                .smembers(&keys::playlist_room_previews(&room_a))
                .await
                .expect("index a")
                .is_empty()
        );
        assert_eq!(
            store
                .smembers(&keys::playlist_room_previews(&room_b))
                .await
                .expect("index b"),
            vec![format!("pv-b-{stamp}")]
        );
        assert_eq!(
            delete_room(&store, &store, &room_b, &live_admin())
                .await
                .expect("cleanup"),
            DeleteOutcome::Deleted
        );
    }

    /// Live-Valkey media sweep: the deleted room's meta, owner entry, blocks,
    /// and index go away; the other room's media survives. Ignored by
    /// default; run with e.g.:
    /// `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test -- --ignored`
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_delete_room_sweeps_indexed_media() {
        use bakasync_media::local::{BlockCache, LocalMediaMeta, MediaMetaStore};

        let url = std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
        let store = Store::connect(&url).await.expect("connect to Valkey");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let room_a = live_room(&store, "md-a", stamp).await;
        let room_b = live_room(&store, "md-b", stamp).await;
        let (id_a, id_b) = (format!("m-a-{stamp}"), format!("m-b-{stamp}"));

        for (room, id) in [(&room_a, &id_a), (&room_b, &id_b)] {
            store
                .meta_put(&LocalMediaMeta {
                    id: id.clone(),
                    room_id: room.clone(),
                    owner_user_id: "owner-1".to_owned(),
                    name: String::new(),
                    size_bytes: None,
                    content_type: None,
                    ready: true,
                    abr: None,
                })
                .await
                .expect("meta");
            store.owner_add(room, "owner-1", id).await.expect("owner");
            store.block_put(id, 0, &[1, 2, 3]).await.expect("block");
        }
        assert_eq!(
            delete_room(&store, &store, &room_a, &live_admin())
                .await
                .expect("delete"),
            DeleteOutcome::Deleted
        );
        for key in [
            keys::local_media(&id_a),
            keys::local_media_blocks(&id_a),
            keys::local_media_block(&id_a, 0),
            keys::local_media_room_owner(&room_a, "owner-1"),
            keys::local_media_room_ids(&room_a),
        ] {
            assert!(!live_exists(&store, &key).await, "{key} must be gone");
        }
        for key in [
            keys::local_media(&id_b),
            keys::local_media_blocks(&id_b),
            keys::local_media_room_owner(&room_b, "owner-1"),
        ] {
            assert!(live_exists(&store, &key).await, "{key} must survive");
        }
        assert!(live_exists(&store, &keys::local_media_block(&id_b, 0)).await);
        assert_eq!(
            store
                .smembers(&keys::local_media_room_ids(&room_b))
                .await
                .expect("index b"),
            vec![id_b.clone()]
        );
        assert_eq!(
            delete_room(&store, &store, &room_b, &live_admin())
                .await
                .expect("cleanup"),
            DeleteOutcome::Deleted
        );
    }
}
