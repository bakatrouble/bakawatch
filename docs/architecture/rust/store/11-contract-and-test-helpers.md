# Storage contract and test helpers

Files: `crates/store/src/sql/contract/{mod,checks,rename}.rs`,
`crates/store/src/test_helpers.rs`.

The contract suite is `sql::contract` and `test_helpers` is a crate-root
module; both are gated on `cfg(any(test, feature = "test-helpers"))`. They are
test support, not library API, and a release build contains none of them.

## Contract suite

`run_storage_contract(repo: &SqlStore) -> Result<(), String>` runs one
behaviour suite through `SqlStore`'s own methods, so SQLite and Postgres prove
the same behaviour. Each phase is a `pub(super)` method on `SqlStore` in
`checks`/`rename`; the two `run_*` entry points are the only free functions.
A failure is `"contract {check}: {detail}"`. Tests assert on `Ok`.
`run_concurrent_renames(repo, tag)` runs the concurrent claim and rename
checks alone; `run_storage_contract` also includes them.

Order of phases:

| Phase | Function | Asserts |
| --- | --- | --- |
| Accounts | `check_accounts` | `create_account("Alice", "hash-1")` wins with a non-empty uid; `Alice`, `ALICE`, `alice`, `aLiCe` are all `NameTaken`; `find_by_username("aLiCe")` returns the row with `username == "Alice"` and `disabled == false`; `find_by_uid` matches; unknown name and uid miss. Returns the uid |
| Disable | `check_disable` | `set_disabled(true)` reads back true; `set_disabled(false)` re-enables |
| Password | `check_password` | Hash reads `hash-1`; `set_password_hash("hash-2")` reads back; an unknown uid returns `None` |
| Identities | `check_identities` | An unlinked `("oidc", "contract-sub-1")` misses; first link is `Linked`; relink is `AlreadyLinked`; lookup points at the uid; `load_identities` contains `oidc`; a second account's link attempt is `Conflict`; unlink is `Removed`; re-unlink is `NoLink`. Returns the second account's uid |
| Rooms | `check_rooms` | `claim_room("contract-room", uid, ...)` wins with owner, `displayName == "Lounge"`, `permanent`; `"Contract-Room"` for another owner is refused (case-insensitive); `find_room` returns the owner; unknown slug misses; a second owner's room is registered; `list_owned_rooms(uid)` is exactly `["contract-room"]` |
| Sweep | `check_sweep` | Registers `contract-temp-old` with `permanent: false`, `now_ms: 1000`; `sweep_candidates(2000)` contains it and not the fresh rooms |
| Rename | `check_room_rename` (in `sql/contract/rename.rs`) | See below |
| Remove | `check_remove` | `remove_room("contract-room")` makes `find_room` miss and the owner list drop it |
| Audit | `check_audit` | Appends three `AuditEntry` values (targets `entry-1`..`entry-3`, `occurred_at` 1 700 000 001..003 s as instants); `list_audit(0, 10)` has at least 3 and contains `entry-1`; `list_audit(1, 1)` is exactly `[entry-2]`; `list_audit(99, 10)` is empty |

### Rename checks (`sql/contract/rename.rs`)

`check_room_rename(uid, other)` (a `SqlStore` method):

1. Registers `rename-src` (owner `uid`, `permanent: false`, `displayName:
   "Src"`) and `rename-taken` (owner `other`, `permanent: true`).
2. `rename_room("rename-src", "Rename-Taken", ...)` → `Taken`; the source must
   still exist with its old id and `permanent == false`.
3. `rename_room("rename-missing", "rename-dst", ...)` → `NotFound`.
4. `check_rename_upgrade`: `rename_room("rename-src", "rename-dst", ...)` →
   `Renamed` with `roomId == "rename-dst"`, `permanent == true`, original owner
   and `displayName`; the old slug stops resolving; the new slug is permanent;
   `list_owned_rooms(uid)` is `["contract-room", "contract-temp-old",
   "rename-dst"]`.

The suite is not run against the Valkey backend; Valkey has its own unit tests
under `crates/store/tests/`.

## Test helpers (`test_helpers.rs`)

Gated on `#[cfg(any(test, feature = "test-helpers"))]`. Never a regular
dependency, so release builds contain none of it. The module may use `expect`
because test setup fails loudly by design.

### Valkey helpers

| Function | Behaviour |
| --- | --- |
| `valkey_test_url() -> String` | `VALKEY_TEST_URL`; panics with an operator hint when unset |
| `connect_store(url)` | `Store::connect` with the default op bound |
| `connect_store_with_timeout(url, op_timeout)` | Explicit bound |
| `connect_test_store()` | Live server plus a unique key prefix |
| `default_test_op_timeout_ms()` | `DEFAULT_OP_TIMEOUT_MS` |
| `unique_prefix()` (private) | `"t:{pid}:{nanos:x}:{n}:"` for one test's keyspace |
| `live_valkey() -> LiveValkey` | Connects to `VALKEY_TEST_URL`, applies a unique prefix, and opens a raw `ConnectionManager` on the same prefix |
| `live_sql(valkey: &Store) -> SqlStore` | In-memory SQLite on a shared-cache name unique per process/counter, with the live Valkey handle attached |
| `live_store() -> crate::Store` | `live_valkey` + `live_sql`, wired with `Store::from_parts` |
| `plant_identity_wrong_type(store, room_id)` | Writes a non-hash value at `room:{id}:identity`, so the identity HASH write fails with a Valkey `WRONGTYPE` error |

`LiveValkey { store: Store, kv: Kv }`.

`Kv` wraps a raw `ConnectionManager` plus the prefix and exposes assertion
commands (`p(key)` applies the prefix):

| Method | Command |
| --- | --- |
| `has_key(key) -> bool` | `EXISTS` |
| `set(key, value)` | `SET` |
| `set_ex(key, value, ttl_secs)` | `SET ... EX` |
| `get(key) -> Option<String>` | `GET` |
| `del(key)` | `DEL` |
| `hset(key, field, value)` | `HSET` |
| `hget(key, field) -> Option<String>` | `HGET` |
| `sadd(key, member)` | `SADD` |
| `set_members(key) -> Vec<String>` | `SMEMBERS`, sorted |
| `list(key) -> Vec<String>` | `LRANGE key 0 -1` |
| `ttl(key) -> Option<i64>` | `TTL`; negative → `None` |
| `expire(key, ttl_secs)` | `EXPIRE` |

Each `Kv` command panics on failure (`expect("raw Valkey command")`).

### SQL helpers

| Function | Behaviour |
| --- | --- |
| `sqlite_test_url(db_file: &Path)` | `sqlite://{path}?mode=rwc` |
| `connect_sqlite_test(db_file)` | `SqlStore::connect_sql_only`; migrations run on connect |
| `connect_sql_only(url)` | No Valkey handle |
| `postgres_test_base_url() -> Option<String>` | `BAKAWATCH_TEST_POSTGRES_URL`, `None` when unset (the test prints SKIP and passes) |
| `connect_postgres_scratch(base_url, db)` | Creates a scratch database through the `postgres` maintenance database, then connects SQL-only |
| `postgres_scratch_url(base_url, db) -> Result<String, DbErr>` | Creates the scratch database and returns its URL, for tests that run migrations in steps |
| `migrate_steps(url, steps)` (`sql/mod.rs`, `cfg(any(test, feature = "test-helpers"))`) | Opens `url` and applies `steps` migrations (all when `None`); the migration test seeds at `Some(2)` and finishes with `None`. Postgres URLs are passed through unchanged |
| `drop_postgres_scratch(base_url, db)` | Best-effort `DROP DATABASE IF EXISTS "{db}" WITH (FORCE)`; a failure only prints |
| `with_postgres_db_name(base, db)` (private) | Parses the URL and replaces its path |
| `create_postgres_database(base_url, db)` (private) | `CREATE DATABASE "{db}"` on the maintenance connection |

Generated scratch names must be `[a-z0-9_]`; quoting is defensive. The caller
drops the database after the run so parallel runs never see each other's data.

## Other store test-only seams

These sit in production modules but are gated on
`cfg(any(test, feature = "test-helpers"))`:

| Item | Location | Purpose |
| --- | --- | --- |
| `SqlStore::connect_sql_only` | `sql/mod.rs` | Connect without Valkey |
| `migrate_steps` | `sql/mod.rs` | Apply a bounded number of migrations |
| `Store::from_parts` | `store/mod.rs` | Build a `Store` from existing Valkey and SQL handles |
| `StoreError::client_msg` | `valkey/conn/mod.rs` | Build a client error from a bare message |
| `valkey::Store::with_key_prefix` | `valkey/conn/mod.rs` | Isolate one test's keyspace |
| `LiveRoomsRepo::slug_indexed` | `repos/live/slug.rs` | Read `room:index` membership |
| `MediaCacheRepo::viewer_get` | `repos/media.rs` | Read back a stored viewer capability |
| `LiveRoomsRepo::cas_state_as_holder_paused` | `repos/live/cas.rs` | Test seam: runs a pause hook between the CAS plan and the Valkey script (`doc(hidden)`) |
