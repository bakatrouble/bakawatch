# Ephemeral repositories (Valkey)

Files: `crates/store/src/repos/leases.rs`, `repos/media.rs`, `repos/sessions.rs`,
`repos/throttles.rs`, `repos/tokens.rs`, and the `Store` methods in
`crates/store/src/store/leases.rs`, `store/password.rs`, `store/throttle.rs`,
`store/tokens.rs`, `store/admin.rs`; types in `leases.rs`, `media.rs`,
`password.rs`, `throttle.rs`, `tokens.rs`, `admin.rs`.

## `LeasesRepo` (`repos/leases.rs`)

```rust
pub struct LeasesRepo { pub(crate) cache: valkey::Store }
```

### Extract locks (`try_acquire` / `renew` / `release`)

| Repo method | `Store` method | Command / script | Returns |
| --- | --- | --- | --- |
| `try_acquire(key, token, ttl_secs)` | `try_acquire` → `set_nx_with_ttl` | `SET key token EX ttl NX` | `true` when this caller won |
| `renew(key, token, ttl_secs)` | `renew` | `RENEW_SCRIPT` | `true` when the token still owned the key and EXPIRE ran |
| `release(key, token)` | `release` | `RELEASE_SCRIPT` | `()`, deletes only when the token matches |

`RENEW_SCRIPT`:

```lua
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("EXPIRE", KEYS[1], ARGV[2])
end
return 0
```

`RELEASE_SCRIPT` is the same shape with `DEL`. Both are owner-checked so a
lease that expired and was re-acquired is never renewed or deleted by the old
holder.

### Resolve leases and the reclaim set

| Repo method | `Store` method | Command / script | Notes |
| --- | --- | --- | --- |
| `write_lease(key, token, ttl_secs)` | `write_lease` | `SET EX` | Unconditional overwrite; key is `media:ytdlp:resolve-lease:{room}:{item}` |
| `lease_owner(key)` | `lease_owner` → `get` | `GET` | `Option<String>` owner token |
| `renew_lease(key, token, ttl_secs)` | `renew_lease` → `renew` | `RENEW_SCRIPT` | Same owner check |
| `release_lease(key, token)` | `release_lease` → `release` | `RELEASE_SCRIPT` | |
| `track_pending(member, set_ttl_secs)` | `track_pending` | `TRACK_SCRIPT` on `media:ytdlp:pending-resolves` | `SADD member` then `EXPIRE set ttl` |
| `untrack_pending(member)` | `untrack_pending` | `UNTRACK_SCRIPT` | `SREM` |
| `pending_members()` | `pending_members` → `smembers` | `SMEMBERS` | `Vec<String>` |

`TRACK_SCRIPT`:

```lua
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1
```

### Pure helpers (`leases.rs`)

| Item | Value / behaviour |
| --- | --- |
| `LOCK_WAIT_POLL` | `150 ms` poll interval while waiting |
| `lock_heartbeat_ttl_secs(timeout_ms)` | `ceil(timeout_ms / 2000) + 5`, clamped to `10..=30` |
| `extract_failover_wait_ms(timeout_ms)` | `timeout_ms * 2 + 15_000` (saturating) |
| `heartbeat_interval(ttl_secs)` | `max(ttl_secs * 1000 / 3, 1000)` ms |
| `fresh_lock_token()` | `"{start_nanos:x}-{pid}-{counter:x}"`, process-unique |
| `encode_pending_member(room_id, item_id)` | `"{room}\t{item}"` |
| `parse_pending_member(member)` | Splits on the first `\t`; `None` for a malformed member (no separator, empty room or empty item) |
| `RESOLVE_ABANDONED` | `"resolve_abandoned"` |
| `reclaim_interval_ms(timeout_ms)` | `max(lock_heartbeat_ttl_secs * 500, 5000)` |
| `LockError<BE, WE>` | `Timeout`, `Backend(BE)`, `Work(WE)` |
| `ReclaimDecision` | `Requeued`, `MarkedError`, `Dropped` |
| `ReclaimOutcome` | `scanned`, `abandoned`, `requeued`, `marked_error`, `dropped`, `dropped_malformed` |

Lock policy (when to acquire, when to wait, the reclaim pass) is documented as
living in `bakawatch-media`; this crate only supplies the primitives.

## `MediaCacheRepo` (`repos/media.rs`)

```rust
pub struct MediaCacheRepo { pub(crate) cache: valkey::Store }
```

### Local media meta and owner sets

| Method | Command / script | Key |
| --- | --- | --- |
| `meta_get(id) -> Option<LocalMediaMeta>` | `GET` | `media:local:{id}`; unparsable JSON → `None` |
| `meta_put(&meta)` | `LOCAL_META_PUT_SCRIPT` | Meta key + `media:local:room:{room}:ids`; serialization failure → `MetaError::Unavailable` |
| `owner_add(room_id, user_id, media_id)` | `LOCAL_OWNER_ADD_SCRIPT` | `media:local:room:{room}:owner:{user}` + room ids |

### Block cache

| Method | Command | Key |
| --- | --- | --- |
| `block_get(media_id, start) -> Option<Vec<u8>>` | `GET` + base64 decode | `media:local:block:{id}:{start}`; decode failure → `None` |
| `block_put(media_id, start, bytes)` | `SET EX 3600` then `block_index_add` | Block key + `media:local:blocks:{id}` |

`block_put` is two commands, not one script: the block may exist with its index
entry missing if the second command fails, and the sweep walks the index only.
`LOCAL_BLOCK_TTL_SECS` is 3600.

### Viewer capabilities

| Method | Command / script | Returns |
| --- | --- | --- |
| `viewer_get(room_id, user_id)` | `GET` | `Option<ViewerCapability>`; unparsable → `None` |
| `viewer_put(room_id, user_id, cap, ttl_secs)` | `VIEWER_PUT_SCRIPT` | `()`; serialization failure → `ViewerError::Unavailable` |
| `viewer_touch(room_id, user_id, ttl_secs)` | `EXPIRE` | `()`; the `bool` result is discarded |
| `viewer_delete(room_id, user_id)` | `VIEWER_DELETE_SCRIPT` | `()` |
| `viewer_delete_room(room_id)` | `VIEWER_SWEEP_SCRIPT` | `()`; the swept count is discarded |
| `viewer_bind(room_id, user_id, token_hash, client_ip, ttl_secs)` | `VIEWER_BIND_SCRIPT` | `true` only when the script returned code `1` |

### yt-dlp negative cache

| Method | Command | Key |
| --- | --- | --- |
| `read_failure(hash) -> Option<String>` | `GET` | `media:ytdlp:neg:{hash}` |
| `write_failure(hash, reason)` | `SET EX 60` | same; `YTDLP_NEG_TTL_SECS` |

### Media types (`src/media.rs`)

`AbrInfo` (`serde(rename_all = "camelCase")`): `status` (always `"ready"` in
practice), `durationSec: f64`, `variants: Vec<AbrVariant>`. Stored on the parent
meta.

`LocalMediaMeta` (`camelCase`):

| Field | JSON | Notes |
| --- | --- | --- |
| `id` | `id` | Media id |
| `room_id` | `roomId` | Owning room |
| `owner_user_id` | `ownerUserId` | Provider identity |
| `name` | `name` | `#[serde(default)]` |
| `size_bytes` | `sizeBytes` | optional, skipped when `None` |
| `content_type` | `contentType` | optional, skipped when `None` |
| `ready` | `ready` | `#[serde(default)]`, false until `local-media:ready` |
| `abr` | `abr` | optional `AbrInfo` |

`ViewerCapability` — **no** `rename_all`, so the stored JSON is snake_case:

| Field | JSON | Notes |
| --- | --- | --- |
| `token_hash` | `token_hash` | Lowercase hex SHA-256 of the `vt` token; the token itself is never stored |
| `user_id` | `user_id` | From `uid=` |
| `room_id` | `room_id` | Room of the viewer key |
| `bound_ip` | `bound_ip` | `#[serde(default)]`, empty until first use |

The bind script reads `cap.token_hash` and `cap.bound_ip`, matching these names.

Errors: `MetaError::Unavailable(String)`, `ViewerError::Unavailable(String)`,
`BlockError::Unavailable(String)`, `RoomCheckError::Store(String)`; each has
`From<StoreError>`.

## `SessionsRepo` (`repos/sessions.rs`)

```rust
pub struct SessionsRepo { pub(crate) cache: valkey::Store }
```

| Method | `Store` method / script | Behaviour |
| --- | --- | --- |
| `create_record(key, index_key, json, ttl_secs, sid, index_ttl_secs)` | `SESSION_WRITE_SCRIPT` | `true` when the session id was free; sets the record and indexes it |
| `save_record(...)` same args | `SESSION_SAVE_SCRIPT` | Overwrites the record and refreshes index membership |
| `get_raw(key)` | `GET` | Raw record JSON |
| `delete_key(key)` | `DEL` | No index update |
| `delete_record(key, sid)` | `SESSION_DELETE_SCRIPT` | Deletes and untracks; returns the owner uid found or `""` |

The record key is `session:{id}`; the index key is `user:{uid}:sessions`. The
caller supplies both TTLs; the store code does not choose them.

### Session index helpers (`store/password.rs`)

| Method | Script | Behaviour |
| --- | --- | --- |
| `session_index_add(uid, sid)` | `TRACK_SESSION_SCRIPT` (`SADD` + `EXPIRE`) | Uses `USER_SESSIONS_TTL_SECS` (31 d) for the index TTL |
| `session_index_ids(uid)` | inline `SMEMBERS` | `Vec<String>` |
| `session_index_remove(uid, sid)` | inline `SREM` | `()` |

`TRACK_SESSION_SCRIPT`:

```lua
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1
```

## `ThrottlesRepo` (`repos/throttles.rs`)

```rust
pub struct ThrottlesRepo { pub(crate) cache: valkey::Store }
```

| Method | `Store` method | Behaviour |
| --- | --- | --- |
| `fail_count(key) -> u64` | `fail_count` | `GET`; unparsable or absent reads as `0` |
| `fail_ttl(key) -> Option<i64>` | `fail_ttl` → `ttl` | Negative TTL → `None` |
| `record_fail(key, ttl_secs) -> u64` | `record_fail` → `incr_with_ttl` | `INCR`, `EXPIRE` only on creation |
| `check_both(ip_key, user_key) -> ThrottleSnapshot` | `check_both` | One script: both `GET`s and both `TTL`s |
| `record_both(ip_key, user_key, ttl_secs) -> (u64, u64)` | `record_both` | One script: both `INCR`s, each `EXPIRE`d only on creation |

`check_both` script:

```lua
local a = redis.call("GET", KEYS[1])
local b = redis.call("GET", KEYS[2])
return {tonumber(a) or 0, tonumber(b) or 0, redis.call("TTL", KEYS[1]), redis.call("TTL", KEYS[2])}
```

`record_both` script:

```lua
local n1 = redis.call("INCR", KEYS[1])
if n1 == 1 then redis.call("EXPIRE", KEYS[1], ARGV[1]) end
local n2 = redis.call("INCR", KEYS[2])
if n2 == 1 then redis.call("EXPIRE", KEYS[2], ARGV[1]) end
return {n1, n2}
```

Negative counts are clamped to 0; negative TTLs map to `None`.

### Throttle types (`src/throttle.rs`)

| Item | Value |
| --- | --- |
| `LOGIN_FAIL_WINDOW_SECS` | `900` |
| `LOGIN_MAX_FAILS_PER_IP` | `10` |
| `LOGIN_MAX_FAILS_PER_USER` | `5` |
| `ThrottleSnapshot` | `ip_fails: u64`, `user_fails: u64`, `ip_ttl: Option<i64>`, `user_ttl: Option<i64>` |
| `login_throttle_keys(client_ip, username)` | `(auth:fail:ip:{ip}, auth:fail:user:{username.to_lowercase()})` |

Throttle policy (when to deny) lives in `bakawatch-api` (`login_throttle`).

## `TokensRepo` (`repos/tokens.rs`)

```rust
pub struct TokensRepo { pub(crate) cache: valkey::Store }
```

| Method | `Store` method | Key | Returns |
| --- | --- | --- | --- |
| `token_get(token)` | `token_get` | `media:proxy:{token}` | `Option<ProxyPayload>`; unparsable → `None` |
| `token_put(token, payload, ttl_secs)` | `token_put` | same | `()`; writes `SET EX` |
| `token_refresh(token, ttl_secs)` | `token_refresh` | same | `()`, `EXPIRE` |
| `by_url_get(url_hash)` | `by_url_get` | `media:proxy:by-url:{hash}` | `Option<String>` token |
| `by_url_put(url_hash, token, ttl_secs)` | `by_url_put` | same | `()` |
| `by_url_refresh(url_hash, ttl_secs)` | `by_url_refresh` | same | `()` |

`Store::token_put` serialises `ProxyPayload` (`serde_json::to_string`; failure
→ `TokenStoreError::Unavailable`). `From<StoreError> for TokenStoreError` maps
every backend failure to `Unavailable(err.to_string())`.

### Token types (`src/tokens.rs`)

| Item | Value / behaviour |
| --- | --- |
| `MEDIA_PROXY_TTL_SECS` | `7 * 24 * 3600` (single source of truth) |
| `PROXY_TOKEN_BYTES` | `32` |
| `PROXY_PATH_PREFIX` | `"/api/media/proxy/"` |
| `proxy_url(token)` | `PROXY_PATH_PREFIX + token` |
| `generate_token()` | 32 random bytes, base64url without padding (43 chars) |
| `url_sha256_hex(url)` | Lowercase hex SHA-256 for the by-url key |
| `synthetic_body_has_raw_uri(body)` | `true` when the body contains `uri="http://…"`, `uri="https://…"`, the single-quoted forms, or a line starting with `http://`/`https://` (case-insensitive, after leading whitespace) |

`ProxyPayload` (stored JSON, no `rename_all`, so snake_case):
`url`, `playlist_body` (optional, skipped), `referer` (optional),
`user_agent` (optional), `room_id` (optional), `media_id` (optional),
`created_at_ms` (always present). `room_id: None` means the token is
room-independent and no room check applies. For a synthetic playlist token,
`url` is an anchor used only for the SSRF check.

`MintMeta`: `playlist_body`, `referer`, `user_agent`, `room_id`, `media_id`
(all defaulted). The mint logic and SSRF gate live in `bakawatch-media`.

`StaleRefreshHook` is a trait with
`fn on_stale_upstream(&self, payload: &ProxyPayload) -> impl Future<Output = ()> + Send`.
`NoopStaleRefresh` implements it as a no-op, so a 409 stands without a refresh.
