# Valkey connection and command layer

Files: `crates/store/src/valkey/mod.rs`, `crates/store/src/valkey/conn/mod.rs`,
`crates/store/src/valkey/conn/strings.rs`,
`crates/store/src/valkey/conn/hash.rs`, `crates/store/src/valkey/timeout.rs`.

## `valkey/mod.rs`

Re-exports:

```rust
pub use conn::{
    APP_ALIVE_TTL_SECS, DEFAULT_OP_TIMEOUT_MS, INCR_WITH_TTL_SCRIPT, LOCAL_BLOCK_TTL_SECS,
    MEDIA_PROXY_TTL_SECS, PLAYLIST_PREVIEW_TTL_SECS, RATE_BUCKET_STALE_TTL_SECS, Store,
    StoreError, VIEWER_CAPABILITY_TTL_SECS, YTDLP_LOCK_MAX_TTL_SECS, YTDLP_LOCK_MIN_TTL_SECS,
    YTDLP_NEG_TTL_SECS,
};
pub const USER_SESSIONS_TTL_SECS: u64 = 31 * 24 * 3600;
pub use timeout::with_timeout;
```

TTL constants defined here:

| Constant | Value | Key family |
| --- | --- | --- |
| `VIEWER_CAPABILITY_TTL_SECS` | `3600` | `viewer:{room}:{user}` |
| `PLAYLIST_PREVIEW_TTL_SECS` | `900` | `playlist:preview:{id}` |
| `MEDIA_PROXY_TTL_SECS` | `7 * 24 * 3600` (re-export of `crate::tokens::MEDIA_PROXY_TTL_SECS`) | `media:proxy:*` |
| `LOCAL_BLOCK_TTL_SECS` | `3600` | `media:local:block:{id}:{start}` |
| `APP_ALIVE_TTL_SECS` | `15` | `app:alive` |
| `RATE_BUCKET_STALE_TTL_SECS` | `300` | `rate:{key}` |
| `YTDLP_LOCK_MIN_TTL_SECS` | `10` | `media:ytdlp:lock:*` |
| `YTDLP_LOCK_MAX_TTL_SECS` | `30` | `media:ytdlp:lock:*` |
| `YTDLP_NEG_TTL_SECS` | `60` | `media:ytdlp:neg:{hash}` |
| `DEFAULT_OP_TIMEOUT_MS` | `2000` | `VALKEY_OP_TIMEOUT_MS` default |
| `USER_SESSIONS_TTL_SECS` | `2678400` (31 d) | `user:{uid}:sessions` |

## `Store` (`conn/mod.rs`)

```rust
#[derive(Clone, Debug)]
pub struct Store {
    conn: redis::aio::ConnectionManager,
    client: Box<redis::Client>,
    op_timeout: Duration,
    prefix: std::sync::Arc<str>,
}
```

`ConnectionManager` multiplexes concurrent commands on one connection and
reconnects automatically; no external pool crate is used. `client` is kept for
`state_pubsub`, because a subscribed connection cannot run other commands.
`prefix` is `""` in production; tests use it for per-test keyspaces.

### `StoreError`

```rust
pub enum StoreError {
    InvalidScheme,                                   // not redis:// or rediss://
    Redis(#[from] redis::RedisError),                // client or command failure
    Timeout { op: &'static str, timeout_ms: u64 },   // per-op bound exceeded
}
```

Two constructors centralise client-side failures so other crates never name
`redis`:

* `StoreError::client_msg(&'static str) -> Self`
* `StoreError::client_detail(code: &'static str, detail: impl Into<String>) -> Self`

Both build `redis::RedisError::from((redis::ErrorKind::Client, ...))`.

### Methods

| Method | Signature | Behaviour |
| --- | --- | --- |
| `run` | `async fn run<T>(&self, op: &'static str, key: Option<&str>, fut) -> Result<T, StoreError>` (private) | Wraps the future in `with_timeout(op, key, self.op_timeout, fut)` |
| `conn` | `fn conn(&self) -> ConnectionManager` (private) | Clones the manager |
| `connect` | `async fn connect(url: &str) -> Result<Self, StoreError>` | `connect_with_timeout(url, 2000 ms)` |
| `connect_with_timeout` | `async fn connect_with_timeout(url: &str, op_timeout: Duration) -> Result<Self, StoreError>` | Rejects URLs not starting `redis://` or `rediss://` with `InvalidScheme`; opens `redis::Client`, then `ConnectionManager::new`; logs `valkey connected` (host only, no credentials) |
| `with_key_prefix` | `fn with_key_prefix(&self, prefix: &str) -> Self` | Clone with every key, channel and script key prefixed; callers still pass unprefixed keys |
| `prefixed` | `fn prefixed(&self, key: &str) -> String` | `format!("{}{key}", self.prefix)`; used by pub/sub callers |
| `pk` | `fn pk(&self, key: &str) -> String` (private) | Alias of `prefixed` |
| `ping` | `async fn ping(&self) -> Result<(), StoreError>` | `PING`; non-`PONG` reply becomes a client error "unexpected PING reply" |
| `publish` | `async fn publish(&self, channel: &str, payload: &str) -> Result<(), StoreError>` | `PUBLISH` on the prefixed channel |
| `state_pubsub` | `async fn state_pubsub(&self) -> Result<redis::aio::PubSub, StoreError>` | `client.get_async_pubsub()`; opens the handle only, no per-op bound (the blocking receive loop is deliberately never timed out) |
| `is_healthy` | `async fn is_healthy(&self) -> bool` | `ping().is_ok()` |
| `incr_with_ttl` | `async fn incr_with_ttl(&self, key: &str, ttl_secs: u64) -> Result<u64, StoreError>` | Runs `INCR_WITH_TTL_SCRIPT` |
| `eval` | `async fn eval<RV>(&self, script: &str, keys: &[&str], args: &[&str]) -> Result<RV, StoreError>` | Prepends `local NS = "<prefix>"\n` to the script, prefixes every `KEYS` entry, then `EVALSHA` with `EVAL` fallback |

`INCR_WITH_TTL_SCRIPT` (public, `#[doc(hidden)]`):

```lua
local n = redis.call("INCR", KEYS[1]); if n == 1 then redis.call("EXPIRE", KEYS[1], ARGV[1]) end; return n
```

Fixed window, not sliding: the TTL is set only when the counter is created.

`eval_on` (free function, also public) is the connection-generic runner:
compute `redis::Script::new(script).get_hash()`, send `EVALSHA`; on a
`NOSCRIPT` server error (`ErrorKind::Server(ServerErrorKind::NoScript)`) resend
plain `EVAL`, which repopulates the cache. Any other error is returned.
`eval_cmd(name, body, keys, args)` builds the command (`arg(body)`,
`arg(keys.len())`, keys, args).

Consequence documented in the code: a timed-out script may still have executed,
so the write is unknown; nothing is retried here and CAS resolves conflicts.

## String commands (`conn/strings.rs`)

Every method applies `pk` and `run`, so each shares the per-operation timeout.

| Method | Signature | Command | Notes |
| --- | --- | --- | --- |
| `get` | `async fn get(&self, key: &str) -> Result<Option<String>, StoreError>` | `GET` | `None` when absent |
| `account_exists` | `async fn account_exists(&self, uid: &str) -> Result<bool, StoreError>` | `EXISTS user:{uid}` | Doc comment describes room-ownership resolution (an identity with an account row is a `user`); no caller in this workspace now that accounts are SQL rows |
| `set` | `async fn set(&self, key: &str, value: &str) -> Result<(), StoreError>` | `SET` | No TTL |
| `set_with_ttl` | `async fn set_with_ttl(&self, key, value, ttl_secs) -> Result<(), StoreError>` | `SET EX` | |
| `set_nx_with_ttl` | `async fn set_nx_with_ttl(&self, key, value, ttl_secs) -> Result<bool, StoreError>` | `SET key value EX ttl NX` | `true` when this caller created the key; used for the yt-dlp extract lock |
| `touch` | `async fn touch(&self, key, ttl_secs) -> Result<bool, StoreError>` | `EXPIRE` | `true` when the key exists; used for sliding TTLs and lock heartbeats |
| `ttl` | `async fn ttl(&self, key: &str) -> Result<Option<i64>, StoreError>` | `TTL` | Negative reply (absent or no expiry) maps to `None` |
| `del` | `async fn del(&self, key: &str) -> Result<(), StoreError>` | `DEL` | Absent key is not an error |
| `mget_many` | `async fn mget_many(&self, keys: &[String]) -> Result<Vec<Option<String>>, StoreError>` | Lua loop of `GET` | One round trip, input order, absent keys `None`; empty input returns empty without a round trip. Documented for batched `room:{id}:state` reads |

`mget_many` script:

```lua
local out = {}
for i, k in ipairs(KEYS) do out[i] = redis.call("GET", k) end
return out
```

## HASH and SET commands (`conn/hash.rs`)

| Method | Signature | Command | Notes |
| --- | --- | --- | --- |
| `hset` | `async fn hset(&self, key, field, value) -> Result<(), StoreError>` | `HSET` | No TTL; used for `room:{id}:identity` |
| `hget` | `async fn hget(&self, key, field) -> Result<Option<String>, StoreError>` | `HGET` | |
| `smembers` | `async fn smembers(&self, key) -> Result<Vec<String>, StoreError>` | `SMEMBERS` | Empty when absent; used for `user:{uid}:identities` and pending-resolve members |
| `hgetall_many` | `async fn hgetall_many(&self, keys: &[String]) -> Result<Vec<Vec<String>>, StoreError>` | Lua loop of `HGETALL` | Flat field/value list per key, input order, missing rows empty; empty input short-circuits |

`hgetall_many` script:

```lua
local out = {}
for i, k in ipairs(KEYS) do out[i] = redis.call("HGETALL", k) end
return out
```

## Per-operation timeout (`timeout.rs`)

```rust
pub async fn with_timeout<T, E>(
    op: &'static str,
    key: Option<&str>,
    timeout: Duration,
    fut: impl Future<Output = Result<T, E>>,
) -> Result<T, StoreError>
where StoreError: From<E>
```

* Success returns the inner result.
* On expiry it computes `timeout_ms = timeout.as_millis() as u64`, redacts the
  key via `bakawatch_telemetry::redact::redact("key", k)`, logs one `warn!`
  (`op`, `key`, `timeout_ms`, "valkey operation timed out"), and returns
  `StoreError::Timeout { op, timeout_ms }`.
* Documented exceptions: the blocking `SUBSCRIBE` receive loop in
  `ws::room_cache` is never timed out; scripts share the bound and may have
  applied, so callers must not retry non-idempotent scripts.

## Command inventory

Commands this crate issues, and where:

| Command | Issued by |
| --- | --- |
| `PING` | `Store::ping`, `is_healthy` |
| `PUBLISH` | `Store::publish` |
| `EVALSHA` / `EVAL` | `Store::eval`, `eval_on` |
| `GET` | `Store::get`, `mget_many` (Lua), session/room/throttle helpers |
| `SET`, `SET EX`, `SET EX NX` | `set`, `set_with_ttl`, `set_nx_with_ttl` |
| `EXISTS` | `account_exists` |
| `EXPIRE` | `touch` |
| `TTL` | `ttl` |
| `DEL` | `del` |
| `HSET`, `HGET`, `HGETALL` | `hset`, `hget`, `hgetall_many` |
| `SMEMBERS`, `SADD`, `SREM`, `SISMEMBER` | `smembers`, and scripts in `scripts.rs`, `store/ops.rs` |
| `SETEX` | session scripts |
| `INCR` | `INCR_WITH_TTL_SCRIPT`, throttle scripts |
| `RENAME`, `ZSCORE`, `ZADD`, `ZREM` | `RENAME_LIVE_KEYS_SCRIPT`, pending-prune scripts |
