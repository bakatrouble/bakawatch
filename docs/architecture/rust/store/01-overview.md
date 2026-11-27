# Crate root, the `Store` handle, and configuration

Files: `crates/store/src/lib.rs`, `crates/store/src/store/mod.rs`,
`crates/store/src/config.rs`, `crates/store/src/store/ops.rs` (module header
only here; the methods are in [04-valkey-scripts.md](04-valkey-scripts.md)).

## `lib.rs`: module inventory

| Module | Visibility | Purpose |
| --- | --- | --- |
| `config` | pub | `StoreArgs` settings |
| `repos` | pub | One module per repo (`accounts`, `identities`, `rooms`, `audit`, `admin`, `throttles`, `live`, `leases`, `tokens`, `media`, `sessions`); each also holds its area's record types, pure helpers and constants |
| `sql` | pub | `SqlStore`, entities, migrations, and (test-only) the `contract` behaviour suite |
| `store` | pub | The `Store` handle and the inherent `Store` method modules |
| `test_helpers` | cfg(test) / feature `test-helpers` | Live Valkey and SQL fixtures for tests |
| `valkey` | pub | Valkey `Store`, keys, scripts, json codec, timeouts |

There is no helper bucket at the crate root: a helper lives with the repo it
serves (`repos::rooms::normalize_custom_slug`, `repos::throttles::ThrottleSnapshot`,
`repos::live::publish::state_publish_payload`, `repos::admin::CreateResult`)
or with the backend that runs it (`valkey::keys`, `valkey::scripts`).

The only crate-root re-export is the `Store` handle:

```rust
pub use store::Store;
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
| `RoomStoreError` | `repos/live/mod.rs` | `Store(StoreError)`, `Json(serde_json::Error)` |
| `CasOutcome` | `repos/live/mod.rs` | `Applied(RoomState)`, `Conflict(Option<RoomState>)`, `Missing` |
| `MetaError`, `ViewerError`, `BlockError`, `RoomCheckError` | `repos/media.rs` | One `Unavailable`/`Store(String)` variant each |
| `TokenStoreError` | `repos/tokens.rs` | `Unavailable(String)` |
| `LockError<BE, WE>` | `repos/leases.rs` | `Timeout`, `Backend(BE)`, `Work(WE)` |
| `SlugNormalizeError` | `repos/rooms.rs` | `Invalid` |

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
