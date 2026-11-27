//! Lua scripts for named atomic store operations.
//!
//! Every Lua script lives here exactly once, byte-identical. The functions
//! that run them live in `store/ops.rs` and the `store/*` method modules; key
//! layout stays in `keys.rs`, so no other crate holds connections, key
//! formats, or script text.

/// Atomically removes the id from `room:index` and from its owner's
/// `user:{uid}:rooms` set (owner parsed from the stored state JSON), then
/// deletes `room:{id}:state`.
pub const RELEASE_SLUG_SCRIPT: &str = r"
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
";

/// Remove the id from `room:index` and, when a second key is given, from
/// that owner's `user:{uid}:rooms` set.
pub const INDEX_SREM_SCRIPT: &str = r"redis.call('SREM', KEYS[1], ARGV[1])
if #KEYS > 1 then redis.call('SREM', KEYS[2], ARGV[1]) end
return 1";

/// Remove the id from `room:pending-prunes`.
pub const PENDING_PRUNE_ZREM_SCRIPT: &str = r"return redis.call('ZREM', KEYS[1], ARGV[1])";

/// Queue a room for owner succession: `ZADD` the id with the prune deadline
/// as its score. A second owner departure moves the deadline.
pub const PENDING_PRUNE_ADD_SCRIPT: &str = r"return redis.call('ZADD', KEYS[1], ARGV[2], ARGV[1])";

/// Room ids whose prune deadline is at or before `ARGV[1]`, oldest first, at
/// most `ARGV[2]` of them.
pub const PENDING_PRUNE_DUE_SCRIPT: &str =
    r"return redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', ARGV[1], 'LIMIT', 0, ARGV[2])";

/// Preview-sweep script: read the `playlist:room:{room}:previews` index,
/// `DEL` each preview key and the index, and return the swept ids.
pub const SWEEP_PREVIEWS_SCRIPT: &str = r#"local ids = redis.call("SMEMBERS", KEYS[1])
for _, id in ipairs(ids) do
  redis.call("DEL", NS .. "playlist:preview:" .. id)
end
redis.call("DEL", KEYS[1])
return ids"#;

/// Media-sweep script: read the `media:local:room:{room}:ids` index, and
/// for each id `DEL` its meta, its per-user owner entry, and its blocks
/// (via `media:local:blocks:{id}`), then remove the index. Returns the
/// swept media ids.
pub const SWEEP_MEDIA_SCRIPT: &str = r#"local ids = redis.call("SMEMBERS", KEYS[1])
local owners = {}
for _, id in ipairs(ids) do
  local meta = redis.call("GET", NS .. "media:local:" .. id)
  if meta then
    local ok, obj = pcall(cjson.decode, meta)
    if ok and obj and obj.ownerUserId then
      owners[NS .. "media:local:room:" .. ARGV[1] .. ":owner:" .. obj.ownerUserId] = true
    end
  end
  redis.call("DEL", NS .. "media:local:" .. id)
  local starts = redis.call("SMEMBERS", NS .. "media:local:blocks:" .. id)
  for _, s in ipairs(starts) do
    redis.call("DEL", NS .. "media:local:block:" .. id .. ":" .. s)
  end
  redis.call("DEL", NS .. "media:local:blocks:" .. id)
end
for okey, _ in pairs(owners) do
  redis.call("DEL", okey)
end
redis.call("DEL", KEYS[1])
return ids"#;

/// Preview write script: `SET` the preview with `EX`, then `SADD` the
/// room's preview index, in one atomic step so room deletion never needs a
/// keyspace SCAN.
pub const SAVE_PREVIEW_SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1], "EX", ARGV[2])
redis.call("SADD", KEYS[2], ARGV[3])
return 1"#;

/// Local-media meta write: `SET` the meta JSON, then `SADD` the id into the
/// room's media index, in one atomic step.
pub const LOCAL_META_PUT_SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1])
redis.call("SADD", KEYS[2], ARGV[2])
return 1"#;

/// Local-media owner write: `SADD` the media id into the per-user owner set
/// and the room's media index, in one atomic step.
pub const LOCAL_OWNER_ADD_SCRIPT: &str = r#"redis.call("SADD", KEYS[1], ARGV[1])
redis.call("SADD", KEYS[2], ARGV[1])
return 1"#;

/// Track one block start in `media:local:blocks:{id}`.
pub const BLOCK_TRACK_SCRIPT: &str = SADD_SCRIPT;

/// Single-key `SADD`: shared by `Store::sadd_member` and
/// `Store::block_index_add`.
pub(crate) const SADD_SCRIPT: &str = r"return redis.call('SADD', KEYS[1], ARGV[1])";

/// Single-key `SISMEMBER`: shared by `Store::set_contains`.
pub(crate) const SET_CONTAINS_SCRIPT: &str = r"return redis.call('SISMEMBER', KEYS[1], ARGV[1])";

/// Viewer capability write: `SET` the capability with `EX`, then `SADD`
/// the user into the room's viewer-members index, so a room sweep never
/// misses a stored key.
pub const VIEWER_PUT_SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1], "EX", ARGV[2])
redis.call("SADD", KEYS[2], ARGV[3])
return 1"#;

/// Viewer capability delete: `DEL` the capability and `SREM` the user from
/// the room's viewer-members index.
pub const VIEWER_DELETE_SCRIPT: &str = r#"redis.call("DEL", KEYS[1])
redis.call("SREM", KEYS[2], ARGV[1])
return 1"#;

/// Viewer room sweep: `DEL` every capability key named by the room's
/// viewer-members index, then drop the index, without scanning the
/// keyspace. Returns the swept member count.
pub const VIEWER_SWEEP_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, u in ipairs(members) do
  redis.call("DEL", NS .. "viewer:" .. ARGV[1] .. ":" .. u)
end
redis.call("DEL", KEYS[1])
return #members"#;

/// Viewer bind: atomic check-bind-refresh. A concurrent first use loses the
/// bind instead of overwriting it. Returns `{1, bound}` on success,
/// `{0, bound-or-empty}` on token/IP mismatch, `{-1, ""}` when the
/// capability is missing or corrupt.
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
/// filled).
pub const SESSION_WRITE_SCRIPT: &str = r#"if redis.call("EXISTS", KEYS[1]) == 1 then return 0 end
redis.call("SETEX", KEYS[1], ARGV[2], ARGV[1])
if ARGV[3] ~= "" then
  redis.call("SADD", KEYS[2], ARGV[3])
  redis.call("EXPIRE", KEYS[2], ARGV[4])
end
return 1"#;

/// Session save script: atomically overwrite a session record and track it
/// (`SETEX`, then the same conditional index `SADD` + `EXPIRE` as
/// [`SESSION_WRITE_SCRIPT`]).
pub const SESSION_SAVE_SCRIPT: &str = r#"redis.call("SETEX", KEYS[1], ARGV[2], ARGV[1])
if ARGV[3] ~= "" then
  redis.call("SADD", KEYS[2], ARGV[3])
  redis.call("EXPIRE", KEYS[2], ARGV[4])
end
return 1"#;

/// Session delete script: atomically drop a session record and untrack it
/// (`GET` the record, `DEL` it, parse the owner's uid out of the stored
/// JSON, and `SREM` the id from `user:{uid}:sessions`). Returns the uid
/// found, or empty when the record was absent or carries none.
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
  redis.call("SREM", NS .. "user:" .. uid .. ":sessions", ARGV[1])
end
return uid"#;

/// Session-revocation sweep: `DEL` every member's `session:{sid}` record,
/// then the index. Stale members cost a no-op `DEL` and still leave.
/// Returns the member count.
pub const REVOKE_SESSIONS_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, sid in ipairs(members) do
  redis.call("DEL", NS .. "session:" .. sid)
end
redis.call("DEL", KEYS[1])
return #members"#;

/// Move a room's key families to its new slug: the live record, the identity
/// hash, the pending-prunes member, and the per-room preview, media, and
/// viewer index sets, and each item's resolved key (`KEYS[12..]` are
/// `(old, new)` pairs). No payload parsing: the durable row moved in SQL
/// already, this only relocates what Valkey holds.
pub const RENAME_LIVE_KEYS_SCRIPT: &str = r"
local from = ARGV[1]
local to = ARGV[2]
local function move_key(src, dst)
  if redis.call('EXISTS', src) == 1 then
    redis.call('RENAME', src, dst)
  end
end
local function move_set(src, dst)
  if redis.call('EXISTS', src) == 1 then
    local members = redis.call('SMEMBERS', src)
    for _, m in ipairs(members) do
      redis.call('SADD', dst, m)
    end
    redis.call('DEL', src)
  end
end
move_key(KEYS[1], KEYS[2])
move_key(KEYS[3], KEYS[4])
local score = redis.call('ZSCORE', KEYS[5], from)
if score then
  redis.call('ZREM', KEYS[5], from)
  redis.call('ZADD', KEYS[5], score, to)
end
move_set(KEYS[6], KEYS[7])
move_set(KEYS[8], KEYS[9])
move_set(KEYS[10], KEYS[11])
-- Per-item resolved keys: KEYS[12..] are (old, new) pairs, one per item.
for k = 12, #KEYS, 2 do
  move_key(KEYS[k], KEYS[k + 1])
end
return 1
";

/// Session index add script: `SADD` the session id, then refresh the
/// index TTL (best-effort liveness signal; the session record is the
/// source of truth).
/// `SADD` the session id, then refresh the index TTL (best-effort liveness
/// signal; the session record is the source of truth).
pub(crate) const TRACK_SESSION_SCRIPT: &str = r#"redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1"#;

/// Lua: renew the TTL only when `token` still owns the lock.
pub(crate) const RENEW_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("EXPIRE", KEYS[1], ARGV[2])
end
return 0
"#;

/// Lua: delete the lock only when `token` still owns it.
pub(crate) const RELEASE_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("DEL", KEYS[1])
end
return 0
"#;

/// Lua: `SADD` the member, then refresh the SET TTL (best-effort reclaim
/// index; the lease key itself is the liveness signal).
pub(crate) const TRACK_SCRIPT: &str = r#"
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1
"#;

/// Lua: `SREM` the member.
pub(crate) const UNTRACK_SCRIPT: &str = r#"return redis.call("SREM", KEYS[1], ARGV[1])"#;

/// The room-state commit: replaces the ephemeral half and the per-item
/// resolved keys in one step, fenced on the room state revision and on the
/// per-room commit lock.
/// `KEYS[1]` is the room state key, `KEYS[2]` the room's commit lock, and
/// `KEYS[k]` (k >= 3) one resolved-item key. `ARGV[1]` is the expected
/// revision (empty: write without the fence, used only when the state key does
/// not exist yet), `ARGV[2]` the new state JSON (already carrying
/// `expected + 1`), `ARGV[3]` the lock token the caller holds (the lock value as lowercase hex), and `ARGV[k + 1]`
/// the value for `KEYS[k]`: JSON to store, or empty to delete the key.
/// Returns `{-1, ''}` when the lock is not held under `ARGV[3]` (checked
/// first: a holder whose lock expired writes nothing), `{0, current}` on a
/// fence mismatch, `{0, ''}` when the state key is absent under a fence (the
/// room is gone), and `{1, new}` on success.
pub(crate) const ROOM_STATE_CAS_SCRIPT: &str = r"
local held = redis.call('GET', KEYS[2])
local function hex(s) return (string.gsub(s, '.', function(c) return string.format('%02x', string.byte(c)) end)) end
if not held or hex(held) ~= ARGV[3] then return {-1, ''} end
local cur = redis.call('GET', KEYS[1])
if ARGV[1] ~= '' then
  if not cur then return {0, ''} end
  local ok, curj = pcall(cjson.decode, cur)
  if not ok or type(curj) ~= 'table' then return {0, cur} end
  local rev = tonumber(curj['revision']) or 0
  if rev ~= tonumber(ARGV[1]) then return {0, cur} end
end
redis.call('SET', KEYS[1], ARGV[2])
for k = 3, #KEYS do
  local value = ARGV[k + 1]
  if value == '' then
    redis.call('DEL', KEYS[k])
  else
    redis.call('SET', KEYS[k], value)
  end
end
return {1, ARGV[2]}
";

/// Whether the lock at KEYS[1] holds the hex token in ARGV[1]. Returns 1 or 0.
pub(crate) const LOCK_HELD_SCRIPT: &str = r"
local held = redis.call('GET', KEYS[1])
if held and (string.gsub(held, '.', function(c) return string.format('%02x', string.byte(c)) end)) == ARGV[1] then
  return 1
end
return 0
";

/// Fixed-window counter: `INCR`, and `EXPIRE` on the first hit.
pub(crate) const INCR_WITH_TTL_SCRIPT: &str = r#"local n = redis.call("INCR", KEYS[1]); if n == 1 then redis.call("EXPIRE", KEYS[1], ARGV[1]) end; return n"#;

/// Session index members: `SMEMBERS` on `user:{uid}:sessions`.
pub(crate) const SESSION_INDEX_IDS_SCRIPT: &str = r#"return redis.call("SMEMBERS", KEYS[1])"#;

/// Login throttle: both counters and both TTLs in one round trip. Negative
/// TTLs (missing key, or a key without an expiry) are passed through; the
/// caller maps them to `None`.
pub(crate) const THROTTLE_CHECK_SCRIPT: &str = r#"local a = redis.call("GET", KEYS[1])
local b = redis.call("GET", KEYS[2])
return {tonumber(a) or 0, tonumber(b) or 0, redis.call("TTL", KEYS[1]), redis.call("TTL", KEYS[2])}"#;

/// Login throttle: `INCR` both counters, `EXPIRE` each only on creation so a
/// failure never extends the fixed window.
pub(crate) const THROTTLE_RECORD_SCRIPT: &str = r#"local n1 = redis.call("INCR", KEYS[1])
if n1 == 1 then redis.call("EXPIRE", KEYS[1], ARGV[1]) end
local n2 = redis.call("INCR", KEYS[2])
if n2 == 1 then redis.call("EXPIRE", KEYS[2], ARGV[1]) end
return {n1, n2}"#;
