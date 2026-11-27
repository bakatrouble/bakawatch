# Crate root, the `Store` handle, and configuration

Files: `crates/store/src/lib.rs`, `crates/store/src/store/mod.rs`,
`crates/store/src/config.rs`, `crates/store/src/store/ops.rs` (module header
only here; the methods are in [04-valkey-scripts.md](04-valkey-scripts.md)).

## `lib.rs`: module inventory

| Module | Visibility | Purpose |
| --- | --- | --- |
| `admin` | pub | Account listing on SQL, session-revocation Lua script |
| `cli_admin` | pub | Site-role and audit constants, `admin create` outcome, `set_site_role` |
| `config` | pub | `StoreArgs` settings |
| `contract` | cfg(test) / feature `test-helpers` | Behaviour suite the SQL backends run in their tests (test support, not a library API) |
| `contract_checks` | cfg(test) / feature `test-helpers`, private | Per-area contract checks |
| `contract_rename` | cfg(test) / feature `test-helpers`, private | Room-rename contract checks |
| `leases` | pub | Lock/lease TTL helpers, tokens, reclaim types, lock scripts |
| `media` | pub | Local media meta, viewer capability, error types |
| `password` | pub | `TRACK_SESSION_SCRIPT` for `user:{uid}:sessions` |
| `publish` | pub | Room-state pub/sub payload encoder and size cap |
| `repos` | pub | Concrete repositories (`accounts`, `identities`, `rooms`, `audit`, `admin`, `throttles`, `live`, `leases`, `tokens`, `media`, `sessions`) |
| `room_state` | pub | `RoomStoreError`, `CasOutcome`, the room-state CAS script |
| `slugs` | pub | Pure slug validation, generation, permanence |
| `sql` | pub | `SqlStore`, entities, migrations |
| `store` | pub | The `Store` handle and the inherent `Store` method modules |
| `test_helpers` | cfg(test) / feature `test-helpers` | Live Valkey and SQL fixtures for tests |
| `throttle` | pub | Login-throttle constants, `ThrottleSnapshot`, key builder |
| `tokens` | pub | Proxy payloads, token and URL-hash helpers, TTL constant |
| `valkey` | pub | Valkey `Store`, keys, scripts, timeouts |

Re-exports at the crate root:

```rust
pub use cli_admin::CreateResult;
pub use repos::rooms::{RenameOutcome, RoomRegistration};
pub use repos::{accounts, identities, rooms};   // modules, not just types
pub use room_state::{CasOutcome, RoomStoreError};
pub use store::Store;
pub use throttle::ThrottleSnapshot;
```

`lib.rs` documentation says the crate holds all I/O (Valkey commands, SQL
queries) and that pure policy stays with callers. That holds for the files
read: no HTTP, WS or domain decisions live here.

## The `Store` handle (`crates/store/src/store/mod.rs`)

```rust
pub struct Store {
    pub accounts: AccountsRepo,
    pub identities: IdentitiesRepo,
    pub rooms: RoomsRepo,
    pub audit: AuditRepo,
    pub admin: AdminRepo,
    pub throttles: ThrottlesRepo,
    pub live: LiveRoomsRepo,
    pub leases: LeasesRepo,
    pub tokens: TokensRepo,
    pub media: MediaCacheRepo,
    pub sessions: SessionsRepo,
}
```

`Store` is `Clone + Debug`. Inner backend handles are fields of the repo
structs, never of `Store`, and are `pub(crate)`, so callers reach data only
through repo methods.

Which backend each repo holds (from `Store::build`):

| Repo | SQL | Valkey |
| --- | --- | --- |
| `accounts` | yes | yes (session index) |
| `identities` | yes | no |
| `rooms` | yes | yes (merges the live half) |
| `live` | yes | yes |
| `leases` | no | yes |
| `tokens` | no | yes |
| `media` | no | yes |
| `sessions` | no | yes |
| `audit` | yes | no |
| `admin` | yes | yes (sessions, room listing merge) |
| `throttles` | no | yes |

Methods:

| Method | Signature | Behaviour |
| --- | --- | --- |
| `is_healthy` | `async fn is_healthy(&self) -> bool` | Delegates to `throttles.cache.is_healthy()`, i.e. a Valkey `PING` |
| `connect` | `async fn connect(valkey_url: &str, op_timeout: Duration, database_url: &str) -> Result<Self, SqlStoreError>` | `valkey::Store::connect_with_timeout`, then `SqlStore::connect(database_url, cache.clone())`; fails if either backend is unreachable |
| `from_parts` | `fn from_parts(cache: valkey::Store, sql: SqlStore) -> Self` | Test/helper constructor, gated on `any(test, feature = "test-helpers")` |
| `build` | `fn build(cache, sql) -> Self` (private) | Clones the two handles into each repo |

Both backends are therefore required; there is no "SQL only" `Store`.

```mermaid
graph LR
  Caller --> Store
  Store --> AccountsRepo
  Store --> IdentitiesRepo
  Store --> RoomsRepo
  Store --> LiveRoomsRepo
  Store --> LeasesRepo
  Store --> TokensRepo
  Store --> MediaCacheRepo
  Store --> SessionsRepo
  Store --> AuditRepo
  Store --> AdminRepo
  Store --> ThrottlesRepo
  AccountsRepo --> SqlStore
  AccountsRepo --> ValkeyStore["valkey::Store"]
  LiveRoomsRepo --> SqlStore
  LiveRoomsRepo --> ValkeyStore
  RoomsRepo --> SqlStore
  AdminRepo --> SqlStore
  AdminRepo --> ValkeyStore
```

## Configuration (`crates/store/src/config.rs`)

```rust
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct StoreArgs {
    pub valkey_url: Option<String>,
    pub valkey_op_timeout_ms: u64,
    pub database_url: String,
}
```

| Field | TOML `[store]` key | Env var | Default | Notes |
| --- | --- | --- | --- | --- |
| `valkey_url` | `valkey_url` | `STORE__VALKEY_URL` | `None` | Required, but enforced by the root crate's validation, not here, so `admin create` and `--help` work without it. Must start with `redis://` or `rediss://` |
| `valkey_op_timeout_ms` | `valkey_op_timeout_ms` | `STORE__VALKEY_OP_TIMEOUT_MS` | `2000` | Range `1..=60000`, enforced by the root crate |
| `database_url` | `database_url` | `STORE__DATABASE_URL` | `sqlite://data/bakawatch.db` | `sqlite:` or `postgres://` only; other schemes are rejected at connect time |

`StoreArgs::database_url_resolved(&self) -> String` returns the trimmed URL.
The module docs state the precedence chain owned by the root crate
(`src/config/loader.rs`): flag, environment, `.env`, TOML, defaults. Nothing
in this file validates cross-field rules.

## Error model

| Type | File | Variants |
| --- | --- | --- |
| `StoreError` | `valkey/conn/mod.rs` | `InvalidScheme`, `Redis(redis::RedisError)`, `Timeout { op, timeout_ms }` |
| `SqlStoreError` | `sql/mod.rs` | `Db(sea_orm::DbErr)`, `Valkey(StoreError)`, `Json(serde_json::Error)`, `Config(String)`, `Unavailable(&'static str)` |
| `RoomStoreError` | `room_state.rs` | `Store(StoreError)`, `Json(serde_json::Error)` |
| `CasOutcome` | `room_state.rs` | `Applied(RoomState)`, `Conflict(Option<RoomState>)`, `Missing` |
| `MetaError`, `ViewerError`, `BlockError`, `RoomCheckError` | `media.rs` | One `Unavailable`/`Store(String)` variant each |
| `TokenStoreError` | `tokens.rs` | `Unavailable(String)` |
| `LockError<BE, WE>` | `leases.rs` | `Timeout`, `Backend(BE)`, `Work(WE)` |
| `SlugNormalizeError` | `slugs.rs` | `Invalid` |

Conversions:

* `From<sea_orm::DbErr> for SqlStoreError` → `Db`.
* `From<StoreError> for SqlStoreError` → `Valkey`.
* `From<RoomStoreError> for SqlStoreError`: `Store` → `Valkey`, `Json` → `Json`.
* `From<serde_json::Error> for SqlStoreError` → `Json`.
* `From<SqlStoreError> for RoomStoreError`: `Valkey` → `Store`, `Json` → `Json`,
  anything else → `Store(StoreError::client_detail("room record", ...))`.
* `From<StoreError>` for `MetaError`, `ViewerError`, `BlockError`,
  `RoomCheckError`, and `TokenStoreError` (→ `Unavailable(err.to_string())`).

`SqlStoreError::Unavailable` exists for `SqlStore::connect_sql_only`, used by
unit tests only: the server always wires Valkey.
