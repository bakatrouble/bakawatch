# Lua scripts and named atomic operations

Files: `crates/store/src/valkey/scripts.rs`,
`crates/store/src/store/ops.rs`.

Every Lua script in the Valkey half lives in `scripts.rs` exactly once. The
methods that run them are inherent methods on `valkey::Store`, in
`store/ops.rs` (room, preview, media, viewer, session, set helpers) or in the
domain module that owns them (`store/leases.rs`, `store/throttle.rs`,
`store/password.rs`, `store/admin.rs`, `store/tokens.rs`, `room_state.rs`,
`leases.rs`).

`Store::eval` prepends `local NS = "<prefix>"\n` to every script, so scripts
that build key names themselves must use `NS`. Scripts that only touch `KEYS`
need no prefix inside the script, because `eval` prefixes `KEYS` entries.

> Observed detail: `CLAIM_SLUG_SCRIPT` and `RELEASE_SLUG_SCRIPT` build the
> owner index key from a raw string literal (`'user:' .. id .. ':rooms'`), not
> `NS`. Under a test key prefix that one write/read lands unprefixed. Both
> scripts are unused in production (SQL owns accounts and room ownership), so
> this only affects tests that call them.

## Script inventory (`scripts.rs`)

### `CLAIM_SLUG_SCRIPT`

Keys: `KEYS[1]` = `room:{slug}:state`, `KEYS[2]` = `room:index`.
Args: `ARGV[1]` = state JSON, `ARGV[2]` = slug.

```lua
if redis.call('SET', KEYS[1], ARGV[1], 'NX') == false then return 0 end
redis.call('SADD', KEYS[2], ARGV[2])
local ok, st = pcall(cjson.decode, ARGV[1])
if ok and type(st) == 'table' and st.ownerKind == 'user' and st.ownerId then
  redis.call('SADD', 'user:' .. st.ownerId .. ':rooms', ARGV[2])
end
return 1
```

Returns `1` when the caller created the state key (claim won), `0` when the
slug was taken. The whole script is atomic.

### `RELEASE_SLUG_SCRIPT`

Keys: `KEYS[1]` = `room:{id}:state`, `KEYS[2]` = `room:index`.
Args: `ARGV[1]` = room id.

Reads the state JSON, `SREM`s the id from `room:index`, `DEL`s the state key,
and — when the JSON names a user owner — `SREM`s the id from
`user:{ownerId}:rooms`. Returns `1`.

### `INDEX_SREM_SCRIPT`

Keys: `KEYS[1]` = `room:index`, optional `KEYS[2]` = `user:{uid}:rooms`.
Args: `ARGV[1]` = room id. Returns `1`.

### `PENDING_PRUNE_ZREM_SCRIPT`

`return redis.call('ZREM', KEYS[1], ARGV[1])` on `room:pending-prunes`.

### `PENDING_PRUNE_ADD_SCRIPT`

`return redis.call('ZADD', KEYS[1], ARGV[2], ARGV[1])`. Keys: `room:pending-prunes`.
Args: `ARGV[1]` = room id, `ARGV[2]` = prune deadline (unix ms). A second owner
departure moves the deadline.

### `PENDING_PRUNE_DUE_SCRIPT`

`ZRANGEBYSCORE KEYS[1] -inf ARGV[1] LIMIT 0 ARGV[2]`: room ids whose deadline is
at or before `ARGV[1]` (unix ms), oldest first, at most `ARGV[2]`.

### `SWEEP_PREVIEWS_SCRIPT`

Keys: `KEYS[1]` = `playlist:room:{room}:previews`.
Returns the swept preview ids.

```lua
local ids = redis.call("SMEMBERS", KEYS[1])
for _, id in ipairs(ids) do redis.call("DEL", NS .. "playlist:preview:" .. id) end
redis.call("DEL", KEYS[1])
return ids
```

### `SWEEP_MEDIA_SCRIPT`

Keys: `KEYS[1]` = `media:local:room:{room}:ids`.
Args: `ARGV[1]` = room id. Returns the swept media ids.

For each id it `GET`s the meta, remembers the owner key named by
`obj.ownerUserId`, `DEL`s the meta, then `SMEMBERS`es
`media:local:blocks:{id}`, `DEL`s every block key named there and the block
index. Finally it deletes the owner sets it collected and the room's media id
set. Nothing is left partially removed.

### `SAVE_PREVIEW_SCRIPT`

Keys: `KEYS[1]` = `playlist:preview:{previewId}`,
`KEYS[2]` = `playlist:room:{room}:previews`.
Args: `ARGV[1]` = JSON, `ARGV[2]` = TTL seconds, `ARGV[3]` = preview id.

`SET key json EX ttl` then `SADD index previewId`. Returns `1`.

### `LOCAL_META_PUT_SCRIPT`

Keys: `KEYS[1]` = `media:local:{id}`, `KEYS[2]` = `media:local:room:{room}:ids`.
Args: `ARGV[1]` = meta JSON, `ARGV[2]` = media id. `SET` without TTL, then
`SADD`. Returns `1`.

### `LOCAL_OWNER_ADD_SCRIPT`

Keys: `KEYS[1]` = `media:local:room:{room}:owner:{user}`,
`KEYS[2]` = `media:local:room:{room}:ids`.
Args: `ARGV[1]` = media id. `SADD` on both. Returns `1`.

### `BLOCK_TRACK_SCRIPT`, `SADD_SCRIPT`, `EXISTS_SCRIPT`, `SET_CONTAINS_SCRIPT`

* `BLOCK_TRACK_SCRIPT` is `SADD_SCRIPT`.
* `SADD_SCRIPT` (`pub(crate)`): `return redis.call('SADD', KEYS[1], ARGV[1])`.
* `EXISTS_SCRIPT` (`pub(crate)`): `return redis.call('EXISTS', KEYS[1])`.
* `SET_CONTAINS_SCRIPT` (`pub(crate)`):
  `return redis.call('SISMEMBER', KEYS[1], ARGV[1])`.

### `VIEWER_PUT_SCRIPT`

Keys: `KEYS[1]` = `viewer:{room}:{user}`, `KEYS[2]` = `viewer:{room}:members`.
Args: `ARGV[1]` = capability JSON, `ARGV[2]` = TTL seconds,
`ARGV[3]` = user id.

`SET ... EX ttl` then `SADD members user`. Returns `1`. Capability and index
land together, so a room sweep never misses a stored key.

### `VIEWER_DELETE_SCRIPT`

`DEL` the capability, `SREM` the user from the members set. Returns `1`.

### `VIEWER_SWEEP_SCRIPT`

Keys: `KEYS[1]` = `viewer:{room}:members`. Args: `ARGV[1]` = room id.
`SMEMBERS`, `DEL NS .. "viewer:" .. room .. ":" .. user` for each, `DEL` the
index, return the member count.

### `VIEWER_BIND_SCRIPT`

Keys: `KEYS[1]` = capability. Args: `ARGV[1]` = `token_hash`,
`ARGV[2]` = `client_ip`, `ARGV[3]` = TTL seconds.

Atomic check-bind-refresh, so a concurrent first use loses the bind instead of
overwriting it:

| Condition | Return |
| --- | --- |
| key absent or corrupt JSON | `{-1, ""}` |
| `cap.token_hash != ARGV[1]` | `{0, cap.bound_ip or ""}` |
| `bound_ip == ""` (first use) | writes `bound_ip = ARGV[2]`, `SET ... EX ttl`, returns `{1, ARGV[2]}` |
| `bound_ip != ARGV[2]` | `{0, bound}` |
| bound IP matches | `EXPIRE key ttl`, returns `{1, bound}` |

### `SESSION_WRITE_SCRIPT`

Keys: `KEYS[1]` = `session:{id}`, `KEYS[2]` = `user:{uid}:sessions`.
Args: `ARGV[1]` = record JSON, `ARGV[2]` = record TTL, `ARGV[3]` = session id
(or empty when the record carries no uid), `ARGV[4]` = index TTL.

`EXISTS` → return `0`. Otherwise `SETEX`, then if `ARGV[3] != ""` `SADD` the
session id and `EXPIRE` the index. Returns `1` when the id was free.

### `SESSION_SAVE_SCRIPT`

Same as `SESSION_WRITE_SCRIPT` without the `EXISTS` guard: `SETEX` always,
then the conditional index `SADD` + `EXPIRE`. Returns `1`.

### `SESSION_DELETE_SCRIPT`

Keys: `KEYS[1]` = `session:{id}`. Args: `ARGV[1]` = session id.

`GET`, `DEL`, decode `rec.data.uid`; when present `SREM NS .. "user:" .. uid ..
":sessions"`. Returns the uid, or `""` when the record was absent or carries
none.

### `RENAME_LIVE_KEYS_SCRIPT`

Args: `ARGV[1]` = old slug, `ARGV[2]` = new slug.

Keys, in order:

| KEYS | Old | New |
| --- | --- | --- |
| 1, 2 | `room:{old}:state` | `room:{new}:state` |
| 3, 4 | `room:{old}:identity` | `room:{new}:identity` |
| 5 | `room:pending-prunes` | same key (ZSCORE/ZREM/ZADD the member) |
| 6, 7 | `playlist:room:{old}:previews` | `playlist:room:{new}:previews` |
| 8, 9 | `media:local:room:{old}:ids` | `media:local:room:{new}:ids` |
| 10, 11 | `viewer:{old}:members` | `viewer:{new}:members` |

`move_key` renames a scalar key when it exists. `move_set` copies members with
`SADD` and deletes the source. The pending-prune member is moved with its ZSet
score preserved. No payload is parsed: the durable row already moved in SQL.
The script ends with an unused `local viewers = redis.call('SMEMBERS',
KEYS[10])` read of the already-emptied old set; its only statement is
`return 1`.

## Named operations (`store/ops.rs`)

All are `impl Store` methods returning `Result<_, crate::valkey::StoreError>`
unless noted.

### Room slug and index

| Method | Calls | Keys / args | Returns |
| --- | --- | --- | --- |
| `room_identity_hash(room_id, user_id)` | `hget` | `room:{id}:identity` field `user_id` | `Option<String>` secret hash |
| `claim_room_slug(slug, state_json) -> bool` | `CLAIM_SLUG_SCRIPT` | `[room_state, room_index]`, `[json, slug]` | `true` when won |
| `release_room_slug(slug)` | `RELEASE_SLUG_SCRIPT` | `[room_state, room_index]`, `[slug]` | `()` |
| `remove_room_from_index(room_id, owner: Option<&str>)` | `INDEX_SREM_SCRIPT` | index + optional owner set, `[room_id]` | `()`; `None` skips the owner set (anonymous owners are never indexed) |
| `remove_room_from_pending(room_id)` | `PENDING_PRUNE_ZREM_SCRIPT` | `room:pending-prunes`, `[room_id]` | `()` |
| `mark_room_pending_prune(room_id, deadline_ms)` | `PENDING_PRUNE_ADD_SCRIPT` | `room:pending-prunes`, `[room_id, deadline]` | `()` |
| `pending_prunes_due(now_ms, limit)` | `PENDING_PRUNE_DUE_SCRIPT` | `room:pending-prunes`, `[now, limit]` | `Vec<String>` room ids |

### Playlist preview and local media

| Method | Calls | Keys / args | Returns |
| --- | --- | --- | --- |
| `sweep_room_previews(room_id)` | `SWEEP_PREVIEWS_SCRIPT` | room preview index | `Vec<String>` swept ids |
| `sweep_room_media(room_id)` | `SWEEP_MEDIA_SCRIPT` | room media ids, `[room_id]` | `Vec<String>` swept ids |
| `preview_put_indexed(preview_id, room_id, json, ttl_secs)` | `SAVE_PREVIEW_SCRIPT` | preview key + room index, `[json, ttl, preview_id]` | `()` |
| `local_meta_put(id, room_id, json)` | `LOCAL_META_PUT_SCRIPT` | `media:local:{id}` + room ids, `[json, id]` | `()` |
| `local_owner_add(room_id, user_id, media_id)` | `LOCAL_OWNER_ADD_SCRIPT` | owner set + room ids, `[media_id]` | `()` |
| `block_index_add(media_id, start)` | `BLOCK_TRACK_SCRIPT` | `media:local:blocks:{id}`, `[start]` | `()` |

### Viewer capabilities

| Method | Calls | Keys / args | Returns |
| --- | --- | --- | --- |
| `viewer_put_capability(room_id, user_id, json, ttl_secs)` | `VIEWER_PUT_SCRIPT` | capability + members, `[json, ttl, user_id]` | `()` |
| `viewer_delete_capability(room_id, user_id)` | `VIEWER_DELETE_SCRIPT` | capability + members, `[user_id]` | `()` |
| `viewer_sweep_room(room_id)` | `VIEWER_SWEEP_SCRIPT` | members, `[room_id]` | `i64` swept member count |
| `viewer_bind_capability(room_id, user_id, token_hash, client_ip, ttl_secs)` | `VIEWER_BIND_SCRIPT` | capability, `[token_hash, client_ip, ttl]` | `(i32, String)` as in the script table |

### Sessions

| Method | Calls | Args | Returns |
| --- | --- | --- | --- |
| `session_create_record(key, index_key, json, ttl_secs, sid, index_ttl_secs)` | `SESSION_WRITE_SCRIPT` | as listed | `true` when the id was free |
| `session_save_record(key, index_key, json, ttl_secs, sid, index_ttl_secs)` | `SESSION_SAVE_SCRIPT` | as listed | `()` |
| `session_delete_record(key, sid)` | `SESSION_DELETE_SCRIPT` | `[sid]` | owner uid found, or empty |

### Generic SET helpers

| Method | Calls | Returns |
| --- | --- | --- |
| `sadd_member(key, member)` | `SADD_SCRIPT` | `()` |
| `key_exists(key)` | `EXISTS_SCRIPT` | `bool` |
| `set_contains(key, member)` | `SET_CONTAINS_SCRIPT` | `bool` |

## Scripts that live outside `scripts.rs`

The following scripts are documented with their methods in
[09-repos-ephemeral.md](09-repos-ephemeral.md):

| Script | File | Purpose |
| --- | --- | --- |
| `INCR_WITH_TTL_SCRIPT` | `valkey/conn/mod.rs` | Fixed-window counter for the login throttle |
| `RENEW_SCRIPT`, `RELEASE_SCRIPT`, `TRACK_SCRIPT`, `UNTRACK_SCRIPT` | `leases.rs` | Owner-checked lock renew/release, pending-resolve set |
| `TRACK_SESSION_SCRIPT` | `password.rs` | Session index add + TTL refresh |
| `REVOKE_SESSIONS_SCRIPT` | `admin.rs` | Delete every indexed session record, then the index |
| `ROOM_STATE_CAS_SCRIPT` | `room_state.rs` | Revision CAS on `room:{id}:state` |
| inline throttle scripts | `store/throttle.rs` | `check_both`, `record_both` |
| inline session-index scripts | `store/password.rs` | SMEMBERS / SREM on `user:{uid}:sessions` |
| inline batch scripts | `valkey/conn/strings.rs`, `valkey/conn/hash.rs` | `mget_many`, `hgetall_many` |
