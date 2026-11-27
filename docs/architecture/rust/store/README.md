# `bakawatch-store` architecture

`crates/store` is the workspace's storage layer. It owns every Valkey command,
every Lua script, and every SQL statement. Policy (when to retry, what a
throttle means, who may mutate a room) lives in the crates above it.

Two backends are wired at once:

* **Valkey** (`redis` crate, `redis::aio::ConnectionManager`) for the
  ephemeral halves: sessions, throttles, media caches, locks, playlist
  previews, viewer capabilities, and the room record's live half.
* **SQL** (SeaORM over SQLite or Postgres) for the durable halves: accounts,
  OIDC identities, the room registry, the audit log.

`crates/store/src/lib.rs` states the boundary explicitly: the crate depends on
`bakawatch-schema` and `bakawatch-telemetry` only.

## Documents

| File | Contents |
| --- | --- |
| [01-overview.md](01-overview.md) | Crate root, the `Store` handle, repo composition, `StoreArgs` config, error types |
| [02-valkey-connection.md](02-valkey-connection.md) | `valkey::Store`, connection, string/HASH commands, per-op timeouts, TTL constants |
| [03-valkey-keys.md](03-valkey-keys.md) | Every key builder, with type, TTL, writer and reader |
| [04-valkey-scripts.md](04-valkey-scripts.md) | Every Lua script and the `Store` method that runs it |
| [05-room-record.md](05-room-record.md) | Room record split (SQL + Valkey), CAS, publish/subscribe, slug, preview and sweep paths |
| [06-sql-schema.md](06-sql-schema.md) | `SqlStore`, entities, migrations, audit table, ER diagram |
| [07-sql-operations.md](07-sql-operations.md) | Account, identity, room and admin SQL operations |
| [08-repos-durable.md](08-repos-durable.md) | Durable repos: `AccountsRepo`, `IdentitiesRepo`, `RoomsRepo`, `AuditRepo`, `AdminRepo` |
| [09-repos-ephemeral.md](09-repos-ephemeral.md) | Ephemeral repos: leases, media, sessions, throttles, tokens and their `Store` methods |
| [10-pure-helpers.md](10-pure-helpers.md) | `slugs`, `cli_admin`, `throttle`, `tokens`, `leases`, `publish` value types and pure helpers |
| [11-contract-and-test-helpers.md](11-contract-and-test-helpers.md) | Shared storage contract suite and the `test-helpers` feature |

## Module map

```mermaid
graph TD
  lib["lib.rs"]
  store["store/ (Store handle)"]
  repos["repos/ (concrete repos)"]
  valkey["valkey/ (connection, keys, scripts)"]
  sql["sql/ (SeaORM, entities, migrations)"]
  room["room_state.rs (CAS types)"]
  pure["slugs, throttle, tokens, leases, media, password, publish, admin, cli_admin, config"]
  contract["contract + contract_checks + contract_rename (cfg test or test-helpers)"]
  helpers["test_helpers (feature test-helpers)"]
  lib --> store
  lib --> repos
  lib --> valkey
  lib --> sql
  lib --> room
  lib --> pure
  lib --> contract
  lib --> helpers
  store --> repos
  repos --> sql
  repos --> valkey
  repos --> room
  valkey --> pure
  sql --> valkey
```

## Reading conventions used in these documents

* Every key string is written exactly as built (unprefixed). A test-only
  prefix applies to keys, channels and script keys (see
  [02-valkey-connection.md](02-valkey-connection.md)).
* "CAS" means compare-and-set on a counter named `revision`. Two counters
  exist: the SQL column `rooms.revision` (fences the durable transaction) and
  the `revision` field inside the Valkey `room:{id}:state` JSON. The commit
  moves the Valkey one and writes the resolved item keys in the same script
  (see [05-room-record.md](05-room-record.md)).
* All Valkey commands run inside `with_timeout`, except the blocking pub/sub
  receive loop, which is outside this crate.
* `crates/store/src/repos/mod.rs` still calls the repos "traits"; the code
  uses concrete structs with inherent methods. The documents follow the code.

## Workers seen

This crate spawns no tasks. The async loops that consume these functions:

| File | Function |
| --- | --- |
| `crates/store/src/valkey/conn/mod.rs` | `Store::state_pubsub` |
| `crates/store/src/repos/live/mod.rs` | `LiveRoomsRepo::subscribe_room_state` |
| `crates/store/src/repos/live/mod.rs` | `LiveRoomsRepo::publish` |
| `crates/store/src/store/ops.rs` | `Store::sweep_room_previews` |
| `crates/store/src/store/ops.rs` | `Store::sweep_room_media` |
| `crates/store/src/repos/media.rs` | `MediaCacheRepo::viewer_delete_room` |
| `crates/store/src/repos/rooms.rs` | `RoomsRepo::sweep_candidates` |
| `crates/store/src/repos/live/sweep.rs` | `delete_keys` |
| `crates/store/src/repos/live/sweep.rs` | `take_room_previews` |
| `crates/store/src/repos/live/sweep.rs` | `take_room_media` |
| `crates/store/src/repos/live/sweep.rs` | `remove_from_index` |
| `crates/store/src/repos/live/sweep.rs` | `remove_from_pending` |

Driving loops outside this crate: `live_subscriber` in
`crates/realtime/src/hub/room_cache.rs`, and `sweep_once` /
`spawn_sweep_task_with_shutdown` in
`crates/realtime/src/room/lifecycle/sweep.rs`.
