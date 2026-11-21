//! Lua scripts for named atomic store operations (SYNC-217, SYNC-219).
//!
//! Every Lua script that used to live in another crate (`ws`, `media`,
//! `api`) is defined here exactly once, byte-identical. The functions that
//! run them live in [`ops`](super::ops); key layout stays in
//! [`keys`](super::keys), so no other crate holds connections, key formats,
//! or script text.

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

/// Single-key `SADD`: shared by `Store::sadd_member` and
/// `Store::block_index_add`.
pub(crate) const SADD_SCRIPT: &str = r#"return redis.call('SADD', KEYS[1], ARGV[1])"#;

/// Single-key `EXISTS`: shared by `Store::key_exists`.
pub(crate) const EXISTS_SCRIPT: &str = r#"return redis.call('EXISTS', KEYS[1])"#;

/// Single-key `SISMEMBER`: shared by `Store::set_contains`.
pub(crate) const SET_CONTAINS_SCRIPT: &str = r#"return redis.call('SISMEMBER', KEYS[1], ARGV[1])"#;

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

/// Atomically move one room record from one slug to another (SYNC-161 slug
/// upgrade): the state JSON — already carrying the new id and
/// `permanent: true` — plus every per-room key family, the `room:index`
/// member, and the owner's `user:{uid}:rooms` member move in one Lua step.
/// Returns `1` on success, `0` when the new slug is taken, `-1` when the
/// old room is unknown. Checks run before the first write, so `0` and `-1`
/// change nothing.
///
/// KEYS[1] old state, KEYS[2] new state, KEYS[3] `room:index`, KEYS[4] the
/// owner's `user:{uid}:rooms` set (or `""` when the owner is anonymous —
/// anonymous rooms are never indexed), KEYS[5]/[6] old/new identity,
/// KEYS[7]/[8] old/new presence, KEYS[9] `room:pending-prunes`,
/// KEYS[10]/[11] old/new playlist-preview index, KEYS[12]/[13] old/new
/// local-media-ids index, KEYS[14]/[15] old/new viewer-members sets.
/// ARGV[1] old slug, ARGV[2] new slug, ARGV[3] new state JSON.
///
/// The per-user local-media owner sets move with their index (users are
/// read from the media metas, like the delete sweep); the viewer capability
/// keys move with their members set (TTL is intentionally not preserved —
/// caps live and die with the room, and rename is rare). The yt-dlp
/// resolve leases (`media:ytdlp:resolve-lease:{room}:{item}`, short-lived)
/// are not enumerated and stay behind to expire.
///
/// Canonical home of the script previously defined in
/// `store::repos::rooms`; re-exported there so existing paths keep working.
pub const RENAME_ROOM_SCRIPT: &str = r#"
if redis.call('EXISTS', KEYS[2]) == 1 then return 0 end
if redis.call('EXISTS', KEYS[1]) == 0 then return -1 end
redis.call('SET', KEYS[2], ARGV[3])
redis.call('DEL', KEYS[1])
redis.call('SREM', KEYS[3], ARGV[1])
redis.call('SADD', KEYS[3], ARGV[2])
if KEYS[4] ~= '' then
  redis.call('SREM', KEYS[4], ARGV[1])
  redis.call('SADD', KEYS[4], ARGV[2])
end
local function move_hash(src, dst)
  local fields = redis.call('HGETALL', src)
  for i = 1, #fields, 2 do
    redis.call('HSET', dst, fields[i], fields[i + 1])
  end
  redis.call('DEL', src)
end
move_hash(KEYS[5], KEYS[6])
move_hash(KEYS[7], KEYS[8])
local score = redis.call('ZSCORE', KEYS[9], ARGV[1])
if score then
  redis.call('ZREM', KEYS[9], ARGV[1])
  redis.call('ZADD', KEYS[9], score, ARGV[2])
end
local previews = redis.call('SMEMBERS', KEYS[10])
for _, pid in ipairs(previews) do
  redis.call('SADD', KEYS[11], pid)
end
redis.call('DEL', KEYS[10])
local media_ids = redis.call('SMEMBERS', KEYS[12])
local owner_keys = {}
for _, id in ipairs(media_ids) do
  redis.call('SADD', KEYS[13], id)
  local meta = redis.call('GET', 'media:local:' .. id)
  if meta then
    local ok, obj = pcall(cjson.decode, meta)
    if ok and type(obj) == 'table' and obj.ownerUserId then
      owner_keys['media:local:room:' .. ARGV[2] .. ':owner:' .. obj.ownerUserId] =
        'media:local:room:' .. ARGV[1] .. ':owner:' .. obj.ownerUserId
    end
  end
end
redis.call('DEL', KEYS[12])
for new_key, old_key in pairs(owner_keys) do
  local members = redis.call('SMEMBERS', old_key)
  for _, m in ipairs(members) do
    redis.call('SADD', new_key, m)
  end
  redis.call('DEL', old_key)
end
local viewers = redis.call('SMEMBERS', KEYS[14])
for _, user_id in ipairs(viewers) do
  local cap = redis.call('GET', 'viewer:' .. ARGV[1] .. ':' .. user_id)
  if cap then
    redis.call('SET', 'viewer:' .. ARGV[2] .. ':' .. user_id, cap)
  end
  redis.call('DEL', 'viewer:' .. ARGV[1] .. ':' .. user_id)
  redis.call('SADD', KEYS[15], user_id)
end
redis.call('DEL', KEYS[14])
return 1
"#;
