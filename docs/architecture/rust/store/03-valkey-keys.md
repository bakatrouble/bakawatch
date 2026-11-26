# Valkey key families

File: `crates/store/src/valkey/keys.rs`. Every function here is pure: it
builds a string and performs no I/O, and it never sets an expiry.

TTL values come from the constants in `valkey/mod.rs` (see
[02-valkey-connection.md](02-valkey-connection.md)) or from the caller.

"Writer"/"reader" name the functions actually in this crate (and, where
visible, the call sites above it). A key marked *no caller in this workspace*
was found only in this crate and its tests; its doc comment describes the
original Valkey-backed design that SQL now replaces.

## Full key table

| Key pattern | Type | TTL | Builder | Writer | Reader |
| --- | --- | --- | --- | --- | --- |
| `room:{id}:state` | String, JSON `EphemeralRoom` | none | `room_state` | `LiveRoomsRepo::claim_record` (SET), `ephemeral_put`, `ephemeral_commit` (`ROOM_STATE_CAS_SCRIPT`, the room-state commit) | `load_states` (MGET in `get_state`, `cas_state`, the admin and sweep listings), `LiveRoomsRepo::room_exists`, `subscribe_room_state` |
| `room:{id}:resolved:{item}` | String, JSON `ResolvedItem` (the resolver output of one playlist item) | none | `room_resolved` | `ROOM_STATE_CAS_SCRIPT` (SET, or DEL when the item returns to pending or is removed), `claim_record` (SET for non-pending items) | `load_states` and `load_resolved` (MGET); moved by `RENAME_LIVE_KEYS_SCRIPT`; deleted by `remove_room_data` |
| `room:{id}:identity` | Hash, `userId → secret hash` | none | `room_identity` | `LiveRoomsRepo::set_identity_hash` (HSET) | `LiveRoomsRepo::identity_hash`, `Store::room_identity_hash` |
| `room:{id}:presence` | Hash | none | `room_presence` | none in this crate | none; only added to the delete garbage list in `crates/realtime/src/room/lifecycle/delete/mod.rs::remove_room_data` |
| `room:index` | Set of room ids | none | `room_index` | `LiveRoomsRepo::claim_record` (SADD) | `LiveRoomsRepo::slug_indexed` (SISMEMBER); removed by `remove_room_from_index`, `release_room_slug` |
| `room:pending-prunes` | ZSet, member = room id, score = prune deadline | doc comment: 60 s prune grace | `room_pending_prunes` | `PENDING_PRUNE_ADD_SCRIPT` via `Store::mark_room_pending_prune` (owner departure) | `PENDING_PRUNE_DUE_SCRIPT` via `Store::pending_prunes_due` (prune pass), `PENDING_PRUNE_ZREM_SCRIPT` via `remove_room_from_pending` |
| `user:{uid}` | Hash, account row | none | `user` | none in this crate (accounts are SQL rows) | none |
| `user:index` | Set of every account uid | none | `user_index` | no caller in this workspace | no caller in this workspace |
| `user:{uid}:rooms` | Set of owned room ids | none | `user_rooms` | `RELEASE_SLUG_SCRIPT` via `Store::release_room_slug` (called by `release_claim`), `INDEX_SREM_SCRIPT` via `remove_room_from_index`; nothing adds members | no caller; owner listings read SQL (`RoomsRepo::list_owned_rooms`) |
| `user:name:{lowercase}` | String, username → uid | none | `user_name` (lowercases the name; prefix `USER_NAME_PREFIX`) | no caller in this workspace | no caller; case-insensitive claims use the SQL unique index |
| `user:{uid}:identities` | Set of login methods | none | `user_identities` | no caller in this workspace | no caller; identities are SQL rows |
| `user:{uid}:oidc` | Set of `user:identity:{provider}:{sub}` keys | none | `user_oidc_index` | no caller in this workspace | no caller |
| `audit:admin` | List of JSON entries | none | `audit_admin` | no caller; `AuditRepo` writes the SQL `audits` table | no caller; `AuditRepo::list_audit` reads SQL |
| `viewer:{roomId}:{userId}` | String, JSON `ViewerCapability` | 3600 s (`VIEWER_CAPABILITY_TTL_SECS`), refreshed on bind | `viewer_capability` | `MediaCacheRepo::viewer_put` (`VIEWER_PUT_SCRIPT`), `viewer_bind` (`VIEWER_BIND_SCRIPT`) | `MediaCacheRepo::viewer_get`; deleted by `viewer_delete`, `viewer_delete_room` |
| `viewer:{roomId}:members` | Set of user ids holding a capability | none | `viewer_room_members` | `VIEWER_PUT_SCRIPT` (SADD); `VIEWER_DELETE_SCRIPT` (SREM) | `VIEWER_SWEEP_SCRIPT`, `RENAME_LIVE_KEYS_SCRIPT` (via `move_live_keys`) |
| `playlist:preview:{previewId}` | String, JSON preview record | 900 s (`PLAYLIST_PREVIEW_TTL_SECS`, caller-supplied) | `playlist_preview` | `LiveRoomsRepo::preview_put_indexed` (`SAVE_PREVIEW_SCRIPT`, SET EX) | `preview_json`, `preview_get`; deleted by `SWEEP_PREVIEWS_SCRIPT` |
| `playlist:room:{room}:previews` | Set of preview ids | none | `playlist_room_previews` | `SAVE_PREVIEW_SCRIPT` (SADD) | `SWEEP_PREVIEWS_SCRIPT`; moved by `RENAME_LIVE_KEYS_SCRIPT` |
| `media:proxy:{token}` | String, JSON `ProxyPayload` | 7 d sliding (`MEDIA_PROXY_TTL_SECS`) | `media_proxy` | `TokensRepo::token_put` (SET EX), `token_refresh` (EXPIRE) | `TokensRepo::token_get` |
| `media:proxy:by-url:{sha256(url)}` | String, token | 7 d sliding | `media_proxy_by_url` (takes lowercase hex SHA-256) | `TokensRepo::by_url_put`, `by_url_refresh` | `TokensRepo::by_url_get` |
| `auth:fail:ip:{ip}` | String counter | 900 s window, set on creation only | `auth_fail_ip` | `ThrottlesRepo::record_fail`, `record_both` (INCR + EXPIRE-once) | `fail_count`, `check_both` |
| `auth:fail:user:{name}` | String counter | 900 s window, set on creation only | `auth_fail_user` (name used verbatim; the caller lowercases) | same as above | same as above |
| `media:ytdlp:lock:{hash}` | String lock token | 10–30 s heartbeat (`lock_heartbeat_ttl_secs`) | `ytdlp_lock` | `LeasesRepo::try_acquire` (SET EX NX), `renew` (`RENEW_SCRIPT`), `release` (`RELEASE_SCRIPT`) | same methods |
| `media:ytdlp:neg:{hash}` | String failure reason | 60 s (`YTDLP_NEG_TTL_SECS`) | `ytdlp_neg` | `MediaCacheRepo::write_failure` | `MediaCacheRepo::read_failure` |
| `media:ytdlp:resolve-lease:{room}:{item}` | String lease token | caller-supplied (lock heartbeat TTL) | `ytdlp_resolve_lease` | `LeasesRepo::write_lease` (SET EX), `renew_lease`, `release_lease` | `lease_owner`, `renew_lease`, `release_lease` |
| `media:ytdlp:pending-resolves` | Set, member `"{room}\t{item}"` | refreshed by `TRACK_SCRIPT` on every add | `ytdlp_pending_resolves` | `LeasesRepo::track_pending` (SADD + EXPIRE) | `pending_members` (SMEMBERS); `untrack_pending` (SREM) |
| `media:local:{id}` | String, JSON `LocalMediaMeta` | none | `local_media` | `MediaCacheRepo::meta_put` (`LOCAL_META_PUT_SCRIPT`) | `meta_get`; removed by `SWEEP_MEDIA_SCRIPT` |
| `media:local:block:{id}:{start}` | String, base64 block bytes | 3600 s (`LOCAL_BLOCK_TTL_SECS`) | `local_media_block` | `MediaCacheRepo::block_put` (SET EX) | `block_get`; removed by `SWEEP_MEDIA_SCRIPT` |
| `media:local:blocks:{id}` | Set of block start offsets | none | `local_media_blocks` | `Store::block_index_add` (SADD) | read by `SWEEP_MEDIA_SCRIPT` |
| `media:local:room:{room}:owner:{user}` | Set of media ids | none | `local_media_room_owner` | `LOCAL_OWNER_ADD_SCRIPT` (SADD) | read/deleted by `SWEEP_MEDIA_SCRIPT` |
| `media:local:room:{room}:ids` | Set of media ids | none | `local_media_room_ids` | `LOCAL_META_PUT_SCRIPT`, `LOCAL_OWNER_ADD_SCRIPT` (SADD) | `SWEEP_MEDIA_SCRIPT`; moved by `RENAME_LIVE_KEYS_SCRIPT` |
| `user:{uid}:sessions` | Set of session ids | 31 d (`USER_SESSIONS_TTL_SECS`), refreshed on every index write | `user_sessions` | `Store::session_index_add` (`TRACK_SESSION_SCRIPT`), `SESSION_WRITE_SCRIPT`, `SESSION_SAVE_SCRIPT` | `Store::session_index_ids`; `session_index_remove` (SREM); `SESSION_DELETE_SCRIPT` (SREM); `REVOKE_SESSIONS_SCRIPT` (SMEMBERS + DEL) |
| `session:{id}` | String, JSON tower-sessions record | sliding ~30 d, TTL supplied by the session layer | `session_record` | `SessionsRepo::create_record` (`SESSION_WRITE_SCRIPT`, SETEX), `save_record` (`SESSION_SAVE_SCRIPT`) | `get_raw`; `delete_record`; `REVOKE_SESSIONS_SCRIPT` |
| `rate:{key}` | String token bucket | 300 s stale (`RATE_BUCKET_STALE_TTL_SECS`) | `rate_limit` | no caller in this workspace | no caller in this workspace |
| `app:alive` | String heartbeat | 15 s (`APP_ALIVE_TTL_SECS`) | `app_alive` | no caller in this workspace | no caller in this workspace |

## Notes on individual families

### Room family

`room:{id}:state` holds only the **ephemeral half** of the room record
(`EphemeralRoom`). Each playlist item's resolver output lives in its own key,
`room:{id}:resolved:{item}`. The durable half is SQL. See
[05-room-record.md](05-room-record.md).

`room:index` is the room-id set used for slug collision checks and listing.
`LiveRoomsRepo::claim_record` adds to it after the SQL row wins; the SQL row is
the actual exclusivity guard.

`room:pending-prunes` is a ZSet of rooms in a grace window before owner
succession. `PENDING_PRUNE_ADD_SCRIPT` writes a member with its deadline when
the owner leaves (`LiveRoomsRepo::mark_pending_prune`); the prune pass reads
the due members with `PENDING_PRUNE_DUE_SCRIPT` and removes each one with
`PENDING_PRUNE_ZREM_SCRIPT` once it is settled.

### Legacy account and audit keys

`user`, `user_name`, `user_identities`, `user_oidc_index`, `user_index` and
`audit_admin` builders describe the pre-SQL Valkey layout. The current code
stores accounts in the SQL `accounts` table, OIDC links in `identities`, and
audit entries in `audits`; see [06-sql-schema.md](06-sql-schema.md). Some doc
comments in `repos/` still say "Append one JSON entry to `audit:admin`" while
the code calls the SQL append; the doc comment is stale, the code is SQL.

Index sets that *are* maintained atomically today (all on the Valkey side):
`viewer:{room}:members`, `playlist:room:{room}:previews`,
`media:local:room:{room}:ids`, `media:local:blocks:{id}`,
`media:local:room:{room}:owner:{user}`, `user:{uid}:sessions` and
`media:ytdlp:pending-resolves`. They exist so a room delete or a session
revoke never needs a keyspace `SCAN`.

### Media-token family

`MEDIA_PROXY_TTL_SECS` has one definition, in `crates/store/src/tokens.rs`,
re-exported by `valkey/conn/mod.rs`. Both `media:proxy:{token}` and
`media:proxy:by-url:{hash}` are sliding: each successful use refreshes the
TTL.

### Throttle family

The fixed window is a design choice: `record_fail`/`record_both` set the expiry
only when the counter is created, so repeated failures never extend the window.

### Session family

Two TTLs are involved:

* the record `session:{id}` gets the TTL the session layer passes
  (`ttl_secs`), which tower-sessions treats as sliding;
* the index `user:{uid}:sessions` always gets `USER_SESSIONS_TTL_SECS`
  (31 d), refreshed on every write, so a live account's index does not expire
  while sessions exist.
