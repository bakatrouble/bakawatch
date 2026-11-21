//! Named atomic store operations (SYNC-217).
//!
//! Every Lua script that used to live in another crate (`ws`, `media`,
//! `api`) is defined here exactly once, byte-identical, and every scripted
//! write runs through a named [`Store`](super::Store) method. Callers pass
//! domain values (slugs, ids, JSON); key layout stays in
//! [`keys`](super::keys) and script text stays here, so no other crate
//! holds connections, key formats, or script text.

use super::Store;
use super::keys;

/// Atomically claims `room:{id}:state` (`SET NX`), adds the id to
/// `room:index`, and — when the state JSON is user-owned (`ownerKind ==
/// "user") — adds the id to `user:{ownerId}:rooms` (anonymous-owned rooms
/// are never indexed). Returns `1` on claim, `0` when the slug is taken.
/// Canonical home of the script previously duplicated in `ws::slugs` and
/// `store::rooms`.
pub const CLAIM_SLUG_SCRIPT: &str = r#"
if redis.call('SET', KEYS[1], ARGV[1], 'NX') == false then
  return 0
end
redis.call('SADD', KEYS[2], ARGV[2])
local ok, st = pcall(cjson.decode, ARGV[1])
if ok and type(st) == 'table' and st.ownerKind == 'user' and st.ownerId then
  redis.call('SADD', 'user:' .. st.ownerId .. ':rooms', ARGV[2])
end
return 1
"#;

/// Atomically removes the id from `room:index` and from its owner's
/// `user:{uid}:rooms` set (owner parsed from the stored state JSON), then
/// deletes `room:{id}:state`. Canonical home of the `ws::slugs`
/// `RELEASE_SCRIPT`.
pub const RELEASE_SLUG_SCRIPT: &str = r#"
local s = redis.call('GET', KEYS[1])
redis.call('SREM', KEYS[2], ARGV[1])
redis.call('DEL', KEYS[1])
if s then
  local ok, st = pcall(cjson.decode, s)
  if ok and type(st) == 'table' and st.ownerKind == 'user' and st.ownerId then
    redis.call('SREM', 'user:' .. st.ownerId .. ':rooms', ARGV[1])
  end
end
return 1
"#;

/// Remove the id from `room:index` and, when a second key is given, from
/// that owner's `user:{uid}:rooms` set. Canonical home of the script
/// previously duplicated in `store::rooms` (`REMOVE_FROM_INDEX_SCRIPT`)
/// and `ws::delete_store` (`SREM`).
pub const INDEX_SREM_SCRIPT: &str = r#"redis.call('SREM', KEYS[1], ARGV[1])
if #KEYS > 1 then redis.call('SREM', KEYS[2], ARGV[1]) end
return 1"#;

/// Remove the id from `room:pending-prunes`. Canonical home of the `ZREM`
/// script previously inline in `ws::delete_store`.
pub const PENDING_PRUNE_ZREM_SCRIPT: &str = r#"return redis.call('ZREM', KEYS[1], ARGV[1])"#;

/// Preview-sweep script: read the `playlist:room:{room}:previews` index,
/// `DEL` each preview key and the index, and return the swept ids.
/// Canonical home of `ws::delete_store::SWEEP_PREVIEWS_SCRIPT`.
pub const SWEEP_PREVIEWS_SCRIPT: &str = r#"local ids = redis.call("SMEMBERS", KEYS[1])
for _, id in ipairs(ids) do
  redis.call("DEL", "playlist:preview:" .. id)
end
redis.call("DEL", KEYS[1])
return ids"#;

/// Media-sweep script: read the `media:local:room:{room}:ids` index, and
/// for each id `DEL` its meta, its per-user owner entry, and its blocks
/// (via `media:local:blocks:{id}`), then remove the index. Returns the
/// swept media ids. Canonical home of
/// `ws::delete_store::SWEEP_MEDIA_SCRIPT`.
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

/// Preview write script: `SET` the preview with `EX`, then `SADD` the
/// room's preview index, in one atomic step so room deletion never needs a
/// keyspace SCAN. Canonical home of
/// `ws::playlist_preview::SAVE_PREVIEW_SCRIPT`.
pub const SAVE_PREVIEW_SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1], "EX", ARGV[2])
redis.call("SADD", KEYS[2], ARGV[3])
return 1"#;

/// Local-media meta write: `SET` the meta JSON, then `SADD` the id into the
/// room's media index, in one atomic step. Canonical home of the
/// `META_PUT_SCRIPT` previously inline in `media::local`.
pub const LOCAL_META_PUT_SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1])
redis.call("SADD", KEYS[2], ARGV[2])
return 1"#;

/// Local-media owner write: `SADD` the media id into the per-user owner set
/// and the room's media index, in one atomic step. Canonical home of the
/// `OWNER_ADD_SCRIPT` previously inline in `media::local`.
pub const LOCAL_OWNER_ADD_SCRIPT: &str = r#"redis.call("SADD", KEYS[1], ARGV[1])
redis.call("SADD", KEYS[2], ARGV[1])
return 1"#;

/// Track one block start in `media:local:blocks:{id}`. Canonical home of
/// the `SADD` script previously inline in `media::local::blocks`.
pub const BLOCK_TRACK_SCRIPT: &str = SADD_SCRIPT;

/// Single-key `SADD`: shared by [`Store::sadd_member`] and
/// [`Store::block_index_add`].
const SADD_SCRIPT: &str = r#"return redis.call('SADD', KEYS[1], ARGV[1])"#;

/// Single-key `EXISTS`: shared by [`Store::key_exists`].
const EXISTS_SCRIPT: &str = r#"return redis.call('EXISTS', KEYS[1])"#;

/// Viewer capability write: `SET` the capability with `EX`, then `SADD`
/// the user into the room's viewer-members index, so a room sweep never
/// misses a stored key. Canonical home of the `viewer_put` script
/// previously inline in `media::local::viewer_valkey`.
pub const VIEWER_PUT_SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1], "EX", ARGV[2])
redis.call("SADD", KEYS[2], ARGV[3])
return 1"#;

/// Viewer capability delete: `DEL` the capability and `SREM` the user from
/// the room's viewer-members index. Canonical home of the `viewer_delete`
/// script previously inline in `media::local::viewer_valkey`.
pub const VIEWER_DELETE_SCRIPT: &str = r#"redis.call("DEL", KEYS[1])
redis.call("SREM", KEYS[2], ARGV[1])
return 1"#;

/// Viewer room sweep: `DEL` every capability key named by the room's
/// viewer-members index, then drop the index, without scanning the
/// keyspace. Returns the swept member count. Canonical home of the
/// `viewer_delete_room` script previously inline in
/// `media::local::viewer_valkey`.
pub const VIEWER_SWEEP_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, u in ipairs(members) do
  redis.call("DEL", "viewer:" .. ARGV[1] .. ":" .. u)
end
redis.call("DEL", KEYS[1])
return #members"#;

/// Viewer bind: atomic check-bind-refresh. A concurrent first use loses the
/// bind instead of overwriting it. Returns `{1, bound}` on success,
/// `{0, bound-or-empty}` on token/IP mismatch, `{-1, ""}` when the
/// capability is missing or corrupt. Canonical home of the `viewer_bind`
/// script previously inline in `media::local::viewer_valkey`.
pub const VIEWER_BIND_SCRIPT: &str = r#"local cur = redis.call("GET", KEYS[1])
if not cur then return {-1, ""} end
local ok, cap = pcall(cjson.decode, cur)
if not ok or type(cap) ~= "table" then return {-1, ""} end
if cap.token_hash ~= ARGV[1] then return {0, cap.bound_ip or ""} end
local bound = cap.bound_ip or ""
if bound == "" then
  cap.bound_ip = ARGV[2]
  redis.call("SET", KEYS[1], cjson.encode(cap), "EX", ARGV[3])
  return {1, ARGV[2]}
end
if bound ~= ARGV[2] then return {0, bound} end
redis.call("EXPIRE", KEYS[1], ARGV[3])
return {1, bound}"#;

/// Session write script: atomically persist a session record and track it —
/// claim the id (`SETEX` only when absent), then `SADD` the id into the
/// owner's `user:{uid}:sessions` index and refresh that index's TTL, all in
/// one Lua step. `ARGV[3]` is the session id, or empty when the record
/// carries no uid (the index step is skipped but the key slot must still be
/// filled). Canonical home of `api::auth::sessions::SESSION_WRITE_SCRIPT`.
pub const SESSION_WRITE_SCRIPT: &str = r#"if redis.call("EXISTS", KEYS[1]) == 1 then return 0 end
redis.call("SETEX", KEYS[1], ARGV[2], ARGV[1])
if ARGV[3] ~= "" then
  redis.call("SADD", KEYS[2], ARGV[3])
  redis.call("EXPIRE", KEYS[2], ARGV[4])
end
return 1"#;

/// Session save script: atomically overwrite a session record and track it
/// (`SETEX`, then the same conditional index `SADD` + `EXPIRE` as
/// [`SESSION_WRITE_SCRIPT`]). Canonical home of
/// `api::auth::sessions::SESSION_SAVE_SCRIPT`.
pub const SESSION_SAVE_SCRIPT: &str = r#"redis.call("SETEX", KEYS[1], ARGV[2], ARGV[1])
if ARGV[3] ~= "" then
  redis.call("SADD", KEYS[2], ARGV[3])
  redis.call("EXPIRE", KEYS[2], ARGV[4])
end
return 1"#;

/// Session delete script: atomically drop a session record and untrack it
/// (`GET` the record, `DEL` it, parse the owner's uid out of the stored
/// JSON, and `SREM` the id from `user:{uid}:sessions`). Returns the uid
/// found, or empty when the record was absent or carries none. Canonical
/// home of `api::auth::sessions::SESSION_DELETE_SCRIPT`.
pub const SESSION_DELETE_SCRIPT: &str = r#"local cur = redis.call("GET", KEYS[1])
redis.call("DEL", KEYS[1])
local uid = ""
if cur then
  local ok, rec = pcall(cjson.decode, cur)
  if ok and type(rec) == "table" and type(rec.data) == "table" and type(rec.data.uid) == "string" then
    uid = rec.data.uid
  end
end
if uid ~= "" then
  redis.call("SREM", "user:" .. uid .. ":sessions", ARGV[1])
end
return uid"#;

impl Store {
    /// The stored secret hash for `user_id` in `room_id`'s identity map,
    /// or `None` when the room or user is unknown. Callers verify the
    /// secret against the hash (argon2id, in the realtime layer).
    pub async fn room_identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, super::StoreError> {
        self.hget(&keys::room_identity(room_id), user_id).await
    }

    /// Atomically claim `slug`, storing `state_json` at
    /// `room:{slug}:state` plus the `room:index` (and owner-index) entries.
    /// `true` when this caller won the slug.
    pub async fn claim_room_slug(
        &self,
        slug: &str,
        state_json: &str,
    ) -> Result<bool, super::StoreError> {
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
    pub async fn release_room_slug(&self, slug: &str) -> Result<(), super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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

    /// Remove the id from `room:pending-prunes`.
    pub async fn remove_room_from_pending(&self, room_id: &str) -> Result<(), super::StoreError> {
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
    ) -> Result<Vec<String>, super::StoreError> {
        let index_key = keys::playlist_room_previews(room_id);
        self.eval(SWEEP_PREVIEWS_SCRIPT, &[index_key.as_str()], &[])
            .await
    }

    /// Atomically sweep one room's local media: read the
    /// `media:local:room:{room}:ids` index, and for each id `DEL` its meta,
    /// its per-user owner entry, and its blocks (via
    /// `media:local:blocks:{id}`), then remove the index. Returns the swept
    /// media ids. One Lua script per room, so no partial state remains.
    pub async fn sweep_room_media(&self, room_id: &str) -> Result<Vec<String>, super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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
    pub async fn viewer_sweep_room(&self, room_id: &str) -> Result<i64, super::StoreError> {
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
    ) -> Result<(i32, String), super::StoreError> {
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
    ) -> Result<bool, super::StoreError> {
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
    ) -> Result<(), super::StoreError> {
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
    ) -> Result<String, super::StoreError> {
        self.eval(SESSION_DELETE_SCRIPT, &[key], &[sid]).await
    }

    /// Add `member` to the SET at `key` (no TTL management).
    pub async fn sadd_member(&self, key: &str, member: &str) -> Result<(), super::StoreError> {
        self.eval::<i64>(SADD_SCRIPT, &[key], &[member])
            .await
            .map(|_| ())
    }

    /// `true` when `key` exists.
    pub async fn key_exists(&self, key: &str) -> Result<bool, super::StoreError> {
        let n: i64 = self.eval(EXISTS_SCRIPT, &[key], &[]).await?;
        Ok(n == 1)
    }

    /// `true` when `member` is in the SET at `key`.
    pub async fn set_contains(&self, key: &str, member: &str) -> Result<bool, super::StoreError> {
        const SCRIPT: &str = r#"return redis.call('SISMEMBER', KEYS[1], ARGV[1])"#;
        let n: i64 = self.eval(SCRIPT, &[key], &[member]).await?;
        Ok(n == 1)
    }
}
