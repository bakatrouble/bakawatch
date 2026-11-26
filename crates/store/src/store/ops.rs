//! Named atomic store operations.
//!
//! Every scripted write runs through a named [`Store`](crate::valkey::Store)
//! method. Callers pass domain values (slugs, ids, JSON); key layout stays
//! in [`keys`](crate::valkey::keys) and script text stays in
//! [`scripts`](crate::valkey::scripts), so no other crate holds connections, key
//! formats, or script text.

use crate::valkey::Store;
use crate::valkey::keys;
pub use crate::valkey::scripts::{
    BLOCK_TRACK_SCRIPT, CLAIM_SLUG_SCRIPT, INDEX_SREM_SCRIPT, LOCAL_META_PUT_SCRIPT,
    LOCAL_OWNER_ADD_SCRIPT, PENDING_PRUNE_ZREM_SCRIPT, RELEASE_SLUG_SCRIPT, SAVE_PREVIEW_SCRIPT,
    SESSION_DELETE_SCRIPT, SESSION_SAVE_SCRIPT, SESSION_WRITE_SCRIPT, SWEEP_MEDIA_SCRIPT,
    SWEEP_PREVIEWS_SCRIPT, VIEWER_BIND_SCRIPT, VIEWER_DELETE_SCRIPT, VIEWER_PUT_SCRIPT,
    VIEWER_SWEEP_SCRIPT,
};
use crate::valkey::scripts::{
    EXISTS_SCRIPT, PENDING_PRUNE_ADD_SCRIPT, PENDING_PRUNE_DUE_SCRIPT, SADD_SCRIPT,
    SET_CONTAINS_SCRIPT,
};

impl Store {
    /// The stored secret hash for `user_id` in `room_id`'s identity map,
    /// or `None` when the room or user is unknown. Callers verify the
    /// secret against the hash (argon2id, in the realtime layer).
    pub async fn room_identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, crate::valkey::StoreError> {
        self.hget(&keys::room_identity(room_id), user_id).await
    }

    /// Atomically claim `slug`, storing `state_json` at
    /// `room:{slug}:state` plus the `room:index` (and owner-index) entries.
    /// `true` when this caller won the slug.
    pub async fn claim_room_slug(
        &self,
        slug: &str,
        state_json: &str,
    ) -> Result<bool, crate::valkey::StoreError> {
        let state_key = keys::room_state(slug);
        let claimed: i32 = self
            .eval(
                CLAIM_SLUG_SCRIPT,
                &[state_key.as_str(), keys::room_index()],
                &[state_json, slug],
            )
            .await?;
        Ok(claimed == 1)
    }

    /// Free a slug: remove the id from `room:index` and delete
    /// `room:{id}:state` in one atomic step (owner index included).
    pub async fn release_room_slug(&self, slug: &str) -> Result<(), crate::valkey::StoreError> {
        let state_key = keys::room_state(slug);
        let _: () = self
            .eval(
                RELEASE_SLUG_SCRIPT,
                &[state_key.as_str(), keys::room_index()],
                &[slug],
            )
            .await?;
        Ok(())
    }

    /// Remove the id from `room:index` and, when `owner` is a user, from
    /// that owner's `user:{uid}:rooms` set. Anonymous owners were never
    /// indexed, so `None` skips the owner set; no keyspace scan is needed.
    pub async fn remove_room_from_index(
        &self,
        room_id: &str,
        owner: Option<&str>,
    ) -> Result<(), crate::valkey::StoreError> {
        let index = keys::room_index();
        let owner_key = owner.map(keys::user_rooms);
        let key_refs: Vec<&str> = match &owner_key {
            Some(key) => vec![index, key.as_str()],
            None => vec![index],
        };
        self.eval::<i64>(INDEX_SREM_SCRIPT, &key_refs, &[room_id])
            .await
            .map(|_| ())
    }

    /// Queue `room_id` in `room:pending-prunes` with `deadline_ms` as its
    /// score (the prune deadline). Re-queuing moves the deadline.
    pub async fn mark_room_pending_prune(
        &self,
        room_id: &str,
        deadline_ms: i64,
    ) -> Result<(), crate::valkey::StoreError> {
        let deadline = deadline_ms.to_string();
        self.eval::<i64>(
            PENDING_PRUNE_ADD_SCRIPT,
            &[keys::room_pending_prunes()],
            &[room_id, deadline.as_str()],
        )
        .await
        .map(|_| ())
    }

    /// Room ids in `room:pending-prunes` whose deadline is at or before
    /// `now_ms`, oldest deadline first, at most `limit`.
    pub async fn pending_prunes_due(
        &self,
        now_ms: i64,
        limit: usize,
    ) -> Result<Vec<String>, crate::valkey::StoreError> {
        let now = now_ms.to_string();
        let limit = limit.to_string();
        self.eval(
            PENDING_PRUNE_DUE_SCRIPT,
            &[keys::room_pending_prunes()],
            &[now.as_str(), limit.as_str()],
        )
        .await
    }

    /// Remove the id from `room:pending-prunes`.
    pub async fn remove_room_from_pending(
        &self,
        room_id: &str,
    ) -> Result<(), crate::valkey::StoreError> {
        self.eval::<i64>(
            PENDING_PRUNE_ZREM_SCRIPT,
            &[keys::room_pending_prunes()],
            &[room_id],
        )
        .await
        .map(|_| ())
    }

    /// Atomically sweep one room's playlist previews: read the
    /// `playlist:room:{room}:previews` index, `DEL` each preview key and the
    /// index itself, and return the swept preview ids. No keyspace scan.
    pub async fn sweep_room_previews(
        &self,
        room_id: &str,
    ) -> Result<Vec<String>, crate::valkey::StoreError> {
        let index_key = keys::playlist_room_previews(room_id);
        self.eval(SWEEP_PREVIEWS_SCRIPT, &[index_key.as_str()], &[])
            .await
    }

    /// Atomically sweep one room's local media: read the
    /// `media:local:room:{room}:ids` index, and for each id `DEL` its meta,
    /// its per-user owner entry, and its blocks (via
    /// `media:local:blocks:{id}`), then remove the index. Returns the swept
    /// media ids. One Lua script per room, so no partial state remains.
    pub async fn sweep_room_media(
        &self,
        room_id: &str,
    ) -> Result<Vec<String>, crate::valkey::StoreError> {
        let ids_key = keys::local_media_room_ids(room_id);
        self.eval(SWEEP_MEDIA_SCRIPT, &[ids_key.as_str()], &[room_id])
            .await
    }

    /// Persist a preview record under `playlist:preview:{preview_id}` with
    /// a TTL, indexed under `playlist:room:{room}:previews`.
    pub async fn preview_put_indexed(
        &self,
        preview_id: &str,
        room_id: &str,
        json: &str,
        ttl_secs: u64,
    ) -> Result<(), crate::valkey::StoreError> {
        let key = keys::playlist_preview(preview_id);
        let index_key = keys::playlist_room_previews(room_id);
        self.eval::<i64>(
            SAVE_PREVIEW_SCRIPT,
            &[key.as_str(), index_key.as_str()],
            &[json, &ttl_secs.to_string(), preview_id],
        )
        .await
        .map(|_| ())
    }

    /// Persist one local-media meta JSON under `media:local:{id}` (no TTL)
    /// and index the id under `media:local:room:{room}:ids`, atomically.
    pub async fn local_meta_put(
        &self,
        id: &str,
        room_id: &str,
        json: &str,
    ) -> Result<(), crate::valkey::StoreError> {
        let meta_key = keys::local_media(id);
        let ids_key = keys::local_media_room_ids(room_id);
        self.eval::<i64>(
            LOCAL_META_PUT_SCRIPT,
            &[meta_key.as_str(), ids_key.as_str()],
            &[json, id],
        )
        .await
        .map(|_| ())
    }

    /// Add `media_id` to the owner's per-room set and the room's media
    /// index, atomically.
    pub async fn local_owner_add(
        &self,
        room_id: &str,
        user_id: &str,
        media_id: &str,
    ) -> Result<(), crate::valkey::StoreError> {
        let owner_key = keys::local_media_room_owner(room_id, user_id);
        let ids_key = keys::local_media_room_ids(room_id);
        self.eval::<i64>(
            LOCAL_OWNER_ADD_SCRIPT,
            &[owner_key.as_str(), ids_key.as_str()],
            &[media_id],
        )
        .await
        .map(|_| ())
    }

    /// Track one block start in `media:local:blocks:{id}`.
    pub async fn block_index_add(
        &self,
        media_id: &str,
        start: u64,
    ) -> Result<(), crate::valkey::StoreError> {
        let blocks_key = keys::local_media_blocks(media_id);
        self.eval::<i64>(
            BLOCK_TRACK_SCRIPT,
            &[blocks_key.as_str()],
            &[start.to_string().as_str()],
        )
        .await
        .map(|_| ())
    }

    /// Store a viewer capability with TTL, indexed under the room's
    /// viewer-members set so a room sweep never misses it.
    pub async fn viewer_put_capability(
        &self,
        room_id: &str,
        user_id: &str,
        json: &str,
        ttl_secs: u64,
    ) -> Result<(), crate::valkey::StoreError> {
        let ttl = ttl_secs.to_string();
        self.eval::<i64>(
            VIEWER_PUT_SCRIPT,
            &[
                keys::viewer_capability(room_id, user_id).as_str(),
                keys::viewer_room_members(room_id).as_str(),
            ],
            &[json, ttl.as_str(), user_id],
        )
        .await
        .map(|_| ())
    }

    /// Delete a viewer capability and drop the user from the room's
    /// viewer-members index.
    pub async fn viewer_delete_capability(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<(), crate::valkey::StoreError> {
        self.eval::<i64>(
            VIEWER_DELETE_SCRIPT,
            &[
                keys::viewer_capability(room_id, user_id).as_str(),
                keys::viewer_room_members(room_id).as_str(),
            ],
            &[user_id],
        )
        .await
        .map(|_| ())
    }

    /// Sweep one room's viewer capabilities via the members index (no
    /// keyspace scan). Returns the swept member count.
    pub async fn viewer_sweep_room(&self, room_id: &str) -> Result<i64, crate::valkey::StoreError> {
        self.eval(
            VIEWER_SWEEP_SCRIPT,
            &[keys::viewer_room_members(room_id).as_str()],
            &[room_id],
        )
        .await
    }

    /// Atomic check-bind-refresh of a viewer capability: returns
    /// `(1, bound_ip)` on success (binding a fresh capability to
    /// `client_ip`), `(0, bound_ip)` on token/IP mismatch, and
    /// `(-1, "")` when the capability is missing or corrupt.
    pub async fn viewer_bind_capability(
        &self,
        room_id: &str,
        user_id: &str,
        token_hash: &str,
        client_ip: &str,
        ttl_secs: u64,
    ) -> Result<(i32, String), crate::valkey::StoreError> {
        let ttl = ttl_secs.to_string();
        self.eval(
            VIEWER_BIND_SCRIPT,
            &[keys::viewer_capability(room_id, user_id).as_str()],
            &[token_hash, client_ip, ttl.as_str()],
        )
        .await
    }

    /// Atomically persist a session record and track it: claim the record
    /// key (`SETEX` only when absent), then `SADD` the session id into the
    /// owner's `user:{uid}:sessions` index and refresh that index's TTL.
    /// Pass an empty `sid` (with any index key) when the record carries no
    /// uid — the index step is skipped. Returns `true` when the claim won.
    pub async fn session_create_record(
        &self,
        key: &str,
        index_key: &str,
        json: &str,
        ttl_secs: u64,
        sid: &str,
        index_ttl_secs: u64,
    ) -> Result<bool, crate::valkey::StoreError> {
        let claimed: i64 = self
            .eval(
                SESSION_WRITE_SCRIPT,
                &[key, index_key],
                &[
                    json,
                    ttl_secs.to_string().as_str(),
                    sid,
                    index_ttl_secs.to_string().as_str(),
                ],
            )
            .await?;
        Ok(claimed == 1)
    }

    /// Atomically overwrite a session record and track it (`SETEX`, then
    /// the same conditional index `SADD` + `EXPIRE` as
    /// [`session_create_record`](Self::session_create_record)).
    pub async fn session_save_record(
        &self,
        key: &str,
        index_key: &str,
        json: &str,
        ttl_secs: u64,
        sid: &str,
        index_ttl_secs: u64,
    ) -> Result<(), crate::valkey::StoreError> {
        self.eval::<i64>(
            SESSION_SAVE_SCRIPT,
            &[key, index_key],
            &[
                json,
                ttl_secs.to_string().as_str(),
                sid,
                index_ttl_secs.to_string().as_str(),
            ],
        )
        .await
        .map(|_| ())
    }

    /// Atomically drop a session record and untrack it. Returns the uid
    /// found in the record, or empty when the record was absent or carries
    /// none.
    pub async fn session_delete_record(
        &self,
        key: &str,
        sid: &str,
    ) -> Result<String, crate::valkey::StoreError> {
        self.eval(SESSION_DELETE_SCRIPT, &[key], &[sid]).await
    }

    /// Add `member` to the SET at `key` (no TTL management).
    pub async fn sadd_member(
        &self,
        key: &str,
        member: &str,
    ) -> Result<(), crate::valkey::StoreError> {
        self.eval::<i64>(SADD_SCRIPT, &[key], &[member])
            .await
            .map(|_| ())
    }

    /// `true` when `key` exists.
    pub async fn key_exists(&self, key: &str) -> Result<bool, crate::valkey::StoreError> {
        let n: i64 = self.eval(EXISTS_SCRIPT, &[key], &[]).await?;
        Ok(n == 1)
    }

    /// `true` when `member` is in the SET at `key`.
    pub async fn set_contains(
        &self,
        key: &str,
        member: &str,
    ) -> Result<bool, crate::valkey::StoreError> {
        let n: i64 = self.eval(SET_CONTAINS_SCRIPT, &[key], &[member]).await?;
        Ok(n == 1)
    }
}
