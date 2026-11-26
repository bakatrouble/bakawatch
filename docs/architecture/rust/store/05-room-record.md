# The room record: durable half, ephemeral half, CAS

Files: `crates/store/src/room_state.rs`,
`crates/store/src/repos/room_record.rs`, `crates/store/src/repos/live/mod.rs`,
`crates/store/src/repos/live/slug.rs`,
`crates/store/src/repos/live/preview.rs`,
`crates/store/src/repos/live/sweep.rs`, `crates/store/src/publish.rs`.

The engine works on one shape, `RoomState` (`crates/schema/src/room/state.rs`).
Storage keeps it as two independently written halves:

* **durable** — SQL row (`rooms.state_json` = `DurableRoom` plus extracted
  columns) written by `durable_*`;
* **ephemeral** — Valkey string `room:{id}:state` (`EphemeralRoom`) written by
  `ephemeral_*`.

A write that changes only ephemeral fields (presence, playback, action log)
never touches SQL. A write that changes only durable fields (playlist,
settings, roles) never rewrites the live record's payload beyond a CAS.

## Field ownership

From `crates/schema/src/room/split.rs`:

**`DurableRoom` (SQL):** `roomId`, `ownerId`, `ownerKind`, `ownerUpdatedAt`,
`creator`, `youtubeIframe`, `sponsorBlock`, `displayName`, `permanent`,
`playlist`, `roles` (map `uid → Role`), `roomSecurity`,
`structuralRevision`, `updatedAt`.

**`EphemeralRoom` (Valkey):** `playback`, `generation`, `actionLog`,
`emptySinceMs`, `participants` (`username`, `connectedAt`, `presence` per
user), `updatedAt`, `revision`.

`merge` rules:

* Every `durable.roles` entry becomes a participant with that role; username,
  `connectedAt` and presence come from the ephemeral half when a row exists,
  otherwise `None` / `0` / defaults.
* Ephemeral participants with no stored role are inserted as `Role::Guest`.
* `updatedAt` is `max(durable.updatedAt, ephemeral.updatedAt)`.
* `generation` and `revision` come from the ephemeral half; `structuralRevision`
  from the durable half.

Two values exist in both places by design:

* `empty_since_ms` — the ephemeral half is authoritative for `merge`, while the
  SQL column is an extracted copy written at insert/registration time so
  `sweep_candidates` can filter without reading Valkey. A room that gains a
  user after the registry write is rechecked against the live value by the
  sweeper.
* the revision counters — `rooms.revision` (SQL) and the ephemeral `revision`
  are independent fences, bumped by their own CAS.

```mermaid
graph TD
  RS["RoomState"] -->|split| DUR["DurableRoom"]
  RS -->|split| EPH["EphemeralRoom"]
  DUR --> SQL[("SQL rooms row: state_json + columns")]
  EPH --> VK[("Valkey room:id:state")]
  SQL -->|durable_load| MERGE["merge()"]
  VK -->|ephemeral_load| MERGE
  MERGE --> OUT["RoomState with revision = ephemeral revision"]
```

## `room_state.rs`

### `ROOM_STATE_CAS_SCRIPT` (`pub(crate)`)

Keys: `KEYS[1]` = `room:{id}:state`. Args: `ARGV[1]` = expected revision,
`ARGV[2]` = new JSON (already carrying `expected + 1`).

```lua
local cur = redis.call('GET', KEYS[1])
if not cur then return {0, ''} end
local ok, curj = pcall(cjson.decode, cur)
if not ok or type(curj) ~= 'table' then return {0, cur} end
local rev = tonumber(curj['revision']) or 0
if rev ~= tonumber(ARGV[1]) then return {0, cur} end
redis.call('SET', KEYS[1], ARGV[2])
return {1, ARGV[2]}
```

Returns `{1, new}` on match, `{0, current}` on mismatch, `{0, ""}` when the key
is absent. A malformed stored record returns `{0, cur}` (raw text), so the
caller treats it as a mismatch.

### `RoomStoreError`

```rust
pub enum RoomStoreError {
    Store(#[from] crate::valkey::StoreError),
    Json(#[from] serde_json::Error),
}
```

`From<SqlStoreError>`: `Valkey` → `Store`, `Json` → `Json`, everything else →
`Store(StoreError::client_detail("room record", ...))`.

### `CasOutcome`

```rust
pub enum CasOutcome {
    Applied(RoomState),          // expected revision matched; stored record
    Conflict(Option<RoomState>), // another writer won; current record when it parses
    Missing,                     // the durable row is absent
}
```

## `repos/room_record.rs` (crate-private)

| Item | Signature | Behaviour |
| --- | --- | --- |
| `DurableRow` | struct { `record: DurableRoom`, `revision: i64` } | One row plus its column revision |
| `durable_load` | `async fn(db, slug) -> Result<Option<DurableRow>, SqlStoreError>` | `room::Entity::find_by_id`; parses `state_json` |
| `durable_insert` | `async fn(db, record: &DurableRoom, empty_since_ms: Option<i64>) -> Result<bool, SqlStoreError>` | `INSERT` with `revision = 0`, `created_at = record.owner_updated_at`, `updated_at = record.updated_at`, `empty_since_ms` from the ephemeral half; a unique violation returns `false` (slug taken) |
| `durable_cas` | `async fn(db, record, expected_revision: i64) -> Result<bool, SqlStoreError>` | `UPDATE ... WHERE slug = record.room_id AND revision = expected`; sets `state_json`, `owner_id`, `owner_kind`, `permanent`, `display_name`, `updated_at`, `revision = expected + 1`; `true` when exactly one row moved |
| `durable_list_owned` | `async fn(db, uid) -> Result<Vec<DurableRoom>, SqlStoreError>` | `WHERE owner_id = uid AND owner_kind = 'user'`; unparsable rows are skipped |
| `durable_list_all` | `async fn(db) -> Result<Vec<DurableRoom>, SqlStoreError>` | Every row, `ORDER BY slug ASC` |
| `durable_remove` | `async fn(db, slug) -> Result<(), SqlStoreError>` | `delete_by_id`; absent rows ignored |
| `ephemeral_load` | `async fn(cache, room_id) -> Result<Option<EphemeralRoom>, StoreError>` | `GET room:{id}:state`; missing, unreadable or pre-split JSON reads as `None` |
| `ephemeral_put` | `async fn(cache, room_id, next) -> Result<(), StoreError>` | Plain `SET`, no fence; fresh-claim path |
| `ephemeral_cas` | `async fn(cache, room_id, expected: u64, next) -> Result<bool, StoreError>` | Runs `ROOM_STATE_CAS_SCRIPT`; `true` when applied |
| `merged` | `fn(durable: DurableRoom, ephemeral: Option<EphemeralRoom>) -> RoomState` | `merge(durable, ephemeral.unwrap_or_else(|| EphemeralRoom::empty(durable.updated_at)))` |
| `owner_kind_str` | `fn(OwnerKind) -> &'static str` | `"user"` / `"anonymous"` |

`ephemeral_load` returns `None` on unparsable JSON rather than an error: a
corrupt live record degrades to "no live half".

## `LiveRoomsRepo` (`repos/live/mod.rs`)

```rust
pub struct LiveRoomsRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
}
```

### `get_state(room_id) -> Result<Option<RoomState>, RoomStoreError>`

1. `durable_load`; `None` → `Ok(None)` (the room does not exist).
2. `ephemeral_load`.
3. `Ok(Some(merged(record, ephemeral)))`.

Callers: `crates/realtime/src/hub/backend.rs`, `dispatch/store_join.rs`,
`room/lifecycle/*`, `room/store.rs`, `resolve/*`, `crates/ws/src/inbound/join.rs`,
`crates/realtime/src/playlist/rest/auth.rs`.

### `put_state(state: &RoomState) -> Result<(), RoomStoreError>`

1. `split(state)` → `(durable, ephemeral)`.
2. Durable half:
   * row exists and `record == durable` → no durable write;
   * row exists and differs → `durable_cas(expected = current.revision)`;
     losing returns `StoreError::client_detail("room record", "durable write
     lost to a concurrent writer")`;
   * no row → `durable_insert`; losing returns `"room row appeared
     concurrently"`.
3. `ephemeral_load`; `stored_revision = stored.revision` or `0`.
4. `ephemeral_changed` compares the stored live record against the new one
   **ignoring** the revision field.
5. `changed = durable_changed || ephemeral_changed`. If nothing changed, the
   current `stored_revision` is republished without a write.
6. If changed: `next_revision = stored_revision.saturating_add(1)`;
   `ephemeral.revision = next_revision`; then either a plain `SET` (no live
   half yet) or `ephemeral_cas(expected = stored_revision)`. A lost CAS returns
   `StoreError::client_detail("room live record", "ephemeral write lost to a
   concurrent writer")`.
7. `saved = merge(durable, ephemeral)` with `saved.revision = published_revision`,
   then `publish(saved)`.

The durable write is not rolled back when the ephemeral write loses; the SQL
row keeps the durable change and the caller sees an error.

### `cas_state(room_id, expected: u64, next: RoomState) -> Result<CasOutcome, RoomStoreError>`

1. `durable_load`; absent → `CasOutcome::Missing`.
2. `ephemeral_load`; `current_revision = 0` or the stored revision.
3. If `current_revision != expected` → `Conflict(stored.record merged)` (or
   `Conflict(None)` when no live half exists).
4. `split(next)`; `ephemeral.revision = expected + 1`.
5. If the durable half differs, `durable_cas(expected = row.revision)`; on loss,
   re-read the row and return `Conflict(Some(merged(latest record, stored)))`.
6. Ephemeral write: plain `SET` when there is no live half, otherwise
   `ephemeral_cas(expected)`.
7. On ephemeral loss, re-read both halves and return
   `Conflict(Some(merged(...)))`.
8. Success: `merge`, `saved.revision = expected + 1`, `publish`, return
   `Applied(saved)`.

Note the two fences differ: the SQL CAS uses the row's column revision, the
Valkey CAS uses the `expected` value the caller read from the live half.

### `publish(&self, state: &RoomState)`

Best effort. Builds `crate::publish::state_publish_payload(state)` and
`PUBLISH`es it on `room:{id}:state`. Failure only logs a warning with the room
id redacted.

### `subscribe_room_state(room_id) -> Result<redis::aio::PubSub, StoreError>`

Opens `state_pubsub` and `SUBSCRIBE`s `prefixed(room_state(room_id))`. The
receive loop lives in `crates/realtime/src/hub/room_cache.rs`.

### Identity hashes

| Method | Command | Key |
| --- | --- | --- |
| `set_identity_hash(room_id, user_id, hash)` | `HSET` | `room:{id}:identity` field `user_id` |
| `identity_hash(room_id, user_id)` | `HGET` via `room_identity_hash` | same |
| `room_exists(room_id) -> Result<bool, RoomCheckError>` | `GET` | `room:{id}:state` present |

`room_exists` answers from the Valkey live key, not the SQL row, and maps a
store failure to `RoomCheckError::Store` (fail closed).

## `repos/live/slug.rs`

| Method | Behaviour |
| --- | --- |
| `claim_slug(slug, state_json) -> Result<bool, StoreError>` | Delegates to `claim_record` |
| `claim_record(slug, state_json)` | Parses `RoomState`, forces `state.room_id = slug`, splits, then: (1) `durable_insert` — the unique slug is the exclusive claim, `false` → `Ok(false)`; (2) `SET room:{slug}:state` with the ephemeral JSON — on error calls `undo_claim` (`release_claim`) and returns the error; (3) `SADD room:index` — on error calls `undo_claim` and returns the error. Success returns `true` |
| `undo_claim(slug)` (private) | `release_claim`; a failure is logged and the original error is returned |
| `release_claim(slug) -> Result<(), StoreError>` | Used when a claim fails after the row is written, and by `finish_claim` in realtime. Order: `DEL room:{slug}:identity`, then `Store::release_room_slug` (SREM index + DEL state), then `durable_remove` last. The SQL row is the claim, so a release that fails partway keeps the slug claimed and a new owner never inherits a stale identity hash |
| `move_live_keys(cache, old_slug, new_slug)` (private, `sql/rooms.rs`) | Called by `RoomsRepo::rename_room` after the SQL row moves. Runs `RENAME_LIVE_KEYS_SCRIPT` (11 keys, see [04-valkey-scripts.md](04-valkey-scripts.md)). The `viewer:{old}:members` set moves with it; the per-viewer `viewer:{old}:{user}` keys are not listed and stay under the old slug until they expire |
| `release_slug(slug)` | `durable_remove`, then `Store::release_room_slug` (SREM index + DEL state; script also drops the owner index) |
| `slug_indexed(slug)` | `SISMEMBER room:index slug` |

SQL errors on this Valkey-facing path become
`StoreError::client_detail("room record", err.to_string())` via `map_sql`.

## `repos/live/preview.rs`

| Method | Command | Key |
| --- | --- | --- |
| `preview_json(preview_id)` | `GET` | `playlist:preview:{id}`; raw JSON, decoding is the caller's job |
| `preview_put_indexed(preview_id, room_id, value, ttl_secs)` | `SAVE_PREVIEW_SCRIPT` | preview key + room preview index |
| `preview_get(key)` | `GET` | caller-supplied raw key |

## `repos/live/sweep.rs`

| Method | Behaviour |
| --- | --- |
| `delete_keys(room_keys: &[String])` | `DEL` each key in order; absent keys ignored |
| `take_room_previews(room_id) -> Result<Vec<String>, SqlStoreError>` | `Store::sweep_room_previews` |
| `take_room_media(room_id) -> Result<Vec<String>, SqlStoreError>` | `Store::sweep_room_media` |
| `remove_from_index(room_id, owner: Option<&str>)` | `Store::remove_room_from_index` |
| `remove_from_pending(room_id)` | `Store::remove_room_from_pending` |

These are called from `crates/realtime/src/room/lifecycle/delete/mod.rs::remove_room_data`,
which also deletes `room:{id}:state`, `room:{id}:identity` and
`room:{id}:presence` through `delete_keys`.

## Pub/sub payload (`publish.rs`)

```rust
pub const STATE_PUBLISH_MAX_BYTES: usize = 64 * 1024;
pub fn state_publish_payload(state: &RoomState) -> String
```

* Serialises the whole `RoomState`.
* Fits and non-empty → `{"revision":N,"state":{...}}`.
* Too large or empty → `{"revision":N,"state":null}`; subscribers then fetch
  the record with one `GET`.
* `serde_json::to_string` failure falls back to the empty string, which takes
  the `state: null` branch.

## Sequence: `put_state`

```mermaid
sequenceDiagram
  participant C as Caller
  participant L as LiveRoomsRepo
  participant S as SQL
  participant V as Valkey
  C->>L: put_state(state)
  L->>L: split(state)
  L->>S: durable_load
  alt record unchanged
    S-->>L: same record
  else record differs
    L->>S: durable_cas(expected revision)
    S-->>L: rows_affected
  else no row
    L->>S: durable_insert
    S-->>L: inserted or unique violation
  end
  L->>V: GET room:id:state
  V-->>L: stored EphemeralRoom
  L->>L: compare ignoring revision
  alt changed
    L->>V: SET or CAS(expected stored revision)
    V-->>L: applied or lost
  end
  L->>V: PUBLISH room:id:state payload
  L-->>C: Ok or error
```

## State machine: `CasOutcome`

```mermaid
stateDiagram-v2
  [*] --> LoadDurable
  LoadDurable --> Missing: no row
  LoadDurable --> CheckRevision: row found
  CheckRevision --> Conflict: stored revision differs
  CheckRevision --> WriteDurable: revision matches
  WriteDurable --> Conflict: durable CAS lost
  WriteDurable --> WriteEphemeral: durable unchanged or moved
  WriteEphemeral --> Conflict: ephemeral CAS lost
  WriteEphemeral --> Applied: both halves written
  Applied --> [*]
  Conflict --> [*]
  Missing --> [*]
```
