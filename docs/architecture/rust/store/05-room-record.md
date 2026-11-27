# The room record: durable, resolved, ephemeral, and the CAS

Files: `crates/store/src/repos/live/mod.rs`,
`crates/store/src/repos/room_record.rs`,
`crates/store/src/repos/live/cas.rs`, `crates/store/src/repos/live/slug.rs`,
`crates/store/src/repos/live/sweep.rs`, `crates/store/src/repos/live/publish.rs`,
`crates/store/src/sql/helpers/room_load.rs`,
`crates/store/src/sql/helpers/room_rows.rs`,
`crates/store/src/sql/helpers/room_write.rs`,
`crates/store/src/sql/helpers/rooms.rs`, and `crates/store/src/sql/mod.rs` (the
store handle and its transactions).

The engine works on one shape, `RoomState` (`crates/schema/src/room/state.rs`),
whose playlist is `Vec<PlaylistItem>` (`crates/schema/src/room/playlist.rs`).
Storage keeps it in three independently written halves:

* **durable**: SQL. The `rooms` row holds the room scalars; `room_roles`,
  `playlist_items`, `playlist_item_chapters`, and
  `playlist_item_sponsor_segments` hold the rest. Written by one transaction
  per durable change.
* **resolved**: one Valkey string per playlist item,
  `room:{id}:resolved:{item}`, holding the resolver output (`ResolvedItem`).
  Absent means pending. Written by the same script as the ephemeral half.
* **commit lock**: `room:{id}:cas-lock`, a Redlock (`rslock` 0.10, one
  Valkey, so quorum 1) held for one `cas_state` or `update_locked`. TTL 5 s,
  extended by a heartbeat every 1.67 s; released by token (see "The commit
  lock" below).
* **ephemeral**: one Valkey string, `room:{id}:state` (`EphemeralRoom`),
  holding playback, presence, the action log, and the ephemeral revision.

Reads merge the three. A write that changes only ephemeral fields (presence,
playback, action log) commits no SQL. A resolver write (resolve, resolve
error, player write-backs, stale refresh) writes the item's resolved key and
moves the live revision. It writes SQL only when it sets a durable field
(title, duration, thumbnail, author, chapters, sponsor segments).

## Field ownership

From `crates/schema/src/room/split.rs` and `items.rs`:

**`DurableRoom` (SQL)**: `roomId`, `ownerId`, `ownerKind`, `ownerUpdatedAt`,
`creator`, `youtubeIframe`, `sponsorBlock` (one native JSON column), `displayName`,
`permanent`, `emptySince`, `playlist` (`Vec<DurableItem>`), `roles` (map
`uid → Role`), `roomSecurity` (join-password record, admission version,
default join role), `instanceId` (the room instance uuid), `createdAt`,
`updatedAt`. The SQL fence `revision` is a column of the row, not a field of
the record.

**`DurableItem` (SQL, one `playlist_items` row plus chapter and segment rows)**:
`id`, `name`, `sourceKind`, `sourceUrl`, `durationSeconds`, `durationMs`,
`thumbnailUrl`, `author`, `importedFromPlaylistId`, `localMediaId`,
`localMimeType`, `localSizeBytes`, `localOriginUserId`, `chapters`,
`sponsorSegments`.

**`ResolvedItem` (Valkey `room:{id}:resolved:{item}`, JSON)**: `ingestStatus`,
`ingestError`, `playbackMode`, `playableUrl`, `mediaStreams`, `textTracks`,
`audioTracks`, `unavailableTextTracks`, `defaultStreamId`, `isLive`.
`ResolvedItem::pending(source_kind)` is the state of an item with no key:
`ingestStatus: "resolving"`, `playbackMode: "relay"` for a `localFile` item
and `""` otherwise, everything else empty.

**`EphemeralRoom` (Valkey `room:{id}:state`)**: `playback`, `generation`,
`actionLog`, `participants` (`username`, `connectedAt`, `presence` per user),
`updatedAt`, `revision`.

`RoomState::merge(durable, ephemeral, resolved)` rules:

* Every `durable.roles` entry becomes a participant with that role; username,
  `connectedAt` and presence come from the ephemeral half when present,
  otherwise `None` / `0` / defaults.
* Ephemeral participants with no stored role are inserted as `Role::Guest`.
* Each durable item merges with `resolved[item.id]`, or with
  `ResolvedItem::pending` when the map has no entry.
* `updatedAt` is `max(durable.updatedAt, ephemeral.updatedAt)`.
* `generation` and `revision` come from the ephemeral half; `emptySince` and
  `createdAt` from the durable half.

`split(state)` is the inverse: it projects the durable scalars and items, the
ephemeral half, and one `ResolvedItem` per item id.

```mermaid
graph TD
  RS["RoomState"] -->|split| DUR["DurableRoom"]
  RS -->|split| EPH["EphemeralRoom"]
  RS -->|split| RES["ResolvedItem per item"]
  DUR --> SQL[("rooms + room_roles + playlist_items + chapter and segment rows")]
  EPH --> VK[("Valkey room:id:state")]
  RES --> VKR[("Valkey room:id:resolved:item")]
  SQL -->|SqlStore::load_rooms batched| MERGE["RoomState::merge()"]
  VK -->|MGET| MERGE
  VKR -->|MGET| MERGE
  MERGE --> OUT["RoomState, revision = ephemeral revision"]
```

## Durable half in SQL

### Batched loading (`sql/helpers/room_load.rs`)

`SqlStore::load_rooms(db, condition, lenient)` returns the matching `rooms`
rows in slug order with their children. The room rows load first; then the
relation loaders (`LoaderTrait::load_many`) fetch the children through the
relations the entities declare: `room_roles` and `playlist_items` for a chunk
of at most 400 rooms, then chapters and segments for a chunk of at most 400
items (the composite `(slug, item_id)` key). Items are ordered by `position` and child
rows by `ord` in memory. A page of rooms costs the same number of queries as
one room. `SqlStore::load_room(db, slug)` is the single-room form. Both are
associated functions on [`SqlStore`](01-overview.md): the caller passes the
connection or the open transaction the read must see, so a read inside a write
transaction reads uncommitted rows.

Each entity type converts itself in `sql/entities/`:
`room::Model::from_record(record, revision)` and `record_parts()`, and the
`from_item`/`into_item`, `from_chapter`/`into_chapter`,
`from_segment`/`into_segment`, and `from_role`/`into_pair` pairs for the child
rows. `sql/helpers/room_rows.rs` keeps only the assembly that no single entity owns:
`SqlStore::record_from_rows(room, children)` ties the room row and the child
rows it was loaded with into one `DurableRoom`, and
`SqlStore::role_models(record)` fans a record's role map out into rows. The
entity row types hold the typed columns (the schema's enums, the date-time
columns, and the `SponsorBlockJson` JSON value); the timestamps are the same
`OffsetDateTime` on both sides, so the conversions move them unchanged. A row
that does not decode after the query (a negative count) is
`SqlStoreError::Corrupt`, never a silent default; a fixed-set text
column outside its enum fails the row query itself.

### Write transactions (`sql/helpers/room_write.rs`)

Every durable write is one transaction, opened by `SqlStore::begin_write`
(`sql/mod.rs`). On SQLite that is `BEGIN IMMEDIATE` (through SeaORM's
`begin_with_options` with `SqliteTransactionMode::Immediate`), so the write
lock is taken at `BEGIN` and a concurrent writer waits instead of failing a
lock upgrade. Postgres keeps a plain `BEGIN`; row locks serialize the same
writers.

`SqlStore::update_room(txn, loaded, next)`:

1. `UPDATE rooms SET <changed columns>, revision = loaded + 1 WHERE slug = ?
   AND revision = loaded`. Zero rows means another writer moved the fence:
   the transaction rolls back and nothing is written. Only columns whose value
   differs from the loaded row are set (`set_changed!`).
2. Roles: removed users are deleted, new users inserted, changed roles updated.
3. Items, against the loaded list:
   * removed items are deleted (their chapter and segment rows cascade);
   * new items are inserted with their chapter and segment rows;
   * a changed item is written in full (`item_set`: every column is `Set`);
   * a moved item (same content, new index) gets its `position` alone;
   * an item's chapter list or segment list is replaced only when that list
     changed.

`SqlStore::insert_room` inserts the row with `revision = 0` and its children; a unique
violation on the slug returns `false` (the claim was lost), and the transaction
is rolled back. `SqlStore::delete_room` is one `DELETE` on `rooms`; the foreign keys
remove the children (see [06-sql-schema.md](06-sql-schema.md)).

### What counts as a durable change

`cas_state` compares the loaded durable record with the next one **ignoring
`updatedAt`** (`same_durable`). Only a change to a durable field or to the item
list is a durable write. Ephemeral activity, and resolver output (which lives
in the resolved keys), never is. A resolver write is a durable change only when
it sets a durable field; the resolver output that is not durable (status, error,
streams, tracks, liveness, playable URL) lives in the key and writes no SQL.

## Resolved items in Valkey

| Event | Effect on `room:{id}:resolved:{item}` |
| --- | --- |
| Item added (add, add local, import) | No key. The item reads as pending: a remote item resolves on first play, a local file waits for its provider. |
| Resolve, resolve error, player `item:error`, local `ready`, stale refresh | The commit writes the key with the new `ResolvedItem`. A value equal to the pending state deletes the key instead. |
| Retry (`playlist.retry`) | The status goes back to `resolving` with the error cleared; the commit writes that key (or deletes it when the rest of the plan is empty). The durable half is unchanged: the commit writes only the key. |
| Item removed | The commit deletes the removed item's key in the same script as the fence bump. |
| Room renamed | `move_live_keys` renames every item key from the old slug to the new one. |
| Room deleted | `remove_room_data` deletes every item key (it reads the item ids from the loaded state). |
| Migration | Nothing is written. Every migrated item reads as pending. |

A key holds no revision of its own: it is fenced by the room's ephemeral
revision in the same script that writes it (see the commit below). A late
resolve for a removed item therefore finds the revision moved and writes
nothing; no key can outlive its item.

## The commit script (`valkey/scripts.rs`)

### `ROOM_STATE_CAS_SCRIPT` (`pub(crate)`)

`KEYS[1]` is `room:{id}:state`; `KEYS[k]` for `k >= 2` is one resolved-item
key. `ARGV[1]` is the expected revision (empty means "write without the fence",
used only when the state key does not exist yet). `ARGV[2]` is the new
ephemeral JSON (already carrying `expected + 1`). `ARGV[k + 1]` is the value for
`KEYS[k]`: JSON to store, or empty to delete the key.

```lua
local cur = redis.call('GET', KEYS[1])
if ARGV[1] ~= '' then
  if not cur then return {0, ''} end
  local ok, curj = pcall(cjson.decode, cur)
  if not ok or type(curj) ~= 'table' then return {0, cur} end
  local rev = tonumber(curj['revision']) or 0
  if rev ~= tonumber(ARGV[1]) then return {0, cur} end
end
redis.call('SET', KEYS[1], ARGV[2])
for k = 2, #KEYS do
  local value = ARGV[k + 1]
  if value == '' then
    redis.call('DEL', KEYS[k])
  else
    redis.call('SET', KEYS[k], value)
  end
end
return {1, ARGV[2]}
```

Returns `{1, new}` on match, `{0, current}` on mismatch, `{0, ""}` when the
state key is absent under a fence (the room is gone, so no item key is
written).

### `RoomStoreError`, `CasOutcome`

```rust
pub enum RoomStoreError {
    Store(#[from] crate::valkey::StoreError),
    Json(#[from] serde_json::Error),
}

pub enum CasOutcome {
    Applied(RoomState),          // the commit landed; the stored record
    Conflict(Option<RoomState>), // another writer won; the current record
    Missing,                     // the durable row is absent
}
```

`From<SqlStoreError>`: `Valkey` maps to `Store`, `Json` to `Json`, everything
else to `Store(StoreError::client_detail("room record", ...))`.

## `repos/room_record.rs` (crate-private)

| Item | Signature | Behaviour |
| --- | --- | --- |
| `load_states` | `async fn(cache: Option<&Store>, rows: Vec<DurableRow>) -> Result<Vec<RoomState>, SqlStoreError>` | One MGET of the state keys and one MGET (chunks of 1000) of every item key of every row; merges each row in order. A missing state key reads as `EphemeralRoom::empty`; `cache: None` (SQL-only tests) reads every room as having no live half and every item as pending |
| `load_resolved` | `async fn(cache, room_id, item_ids) -> Result<HashMap<String, ResolvedItem>, StoreError>` | One MGET of one room's item keys; absent and corrupt values are left out (corrupt is logged and reads as pending) |
| `ephemeral_load` | `async fn(cache, room_id) -> Result<Option<EphemeralRoom>, StoreError>` | `GET room:{id}:state`; missing or unparsable reads as `None` |
| `ephemeral_put` | `async fn(cache, room_id, next) -> Result<(), StoreError>` | Plain `SET`, no fence; the fresh-claim path |
| `ephemeral_commit` | `async fn(cache, room_id, expected: Option<u64>, next, items: &[(key, json)]) -> Result<bool, StoreError>` | Runs `ROOM_STATE_CAS_SCRIPT`; `true` when applied. `expected: None` writes unfenced |
| `encode_resolved` | `fn(item, source_kind) -> Result<String, StoreError>` | JSON of a `ResolvedItem`, or `""` when it equals the pending state (the key is then deleted) |
| `move_live_keys` | `async fn(cache, old_slug, new_slug, item_ids) -> Result<(), StoreError>` | `RENAME_LIVE_KEYS_SCRIPT` with the 11 family keys and one `(old, new)` pair per item |

## `LiveRoomsRepo` (`repos/live/mod.rs`, `repos/live/cas.rs`)

```rust
pub struct LiveRoomsRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
}
```

### `get_state(room_id) -> Result<Option<RoomState>, RoomStoreError>`

The SQL row and the Valkey half are two reads, so the fence is read before
and after them: `fence_of` (the ephemeral revision, `0` when absent), the
`SqlStore::load_room` row, `load_states` (the state key and the item keys), then
`fence_of` again. A moved fence retries, up to 8 reads, and then returns a `client_detail`
error. Without the check a commit landing between the reads pairs the old row
with the new fence, and a caller that writes on that pair undoes the commit (the
playlist add that vanished in the e2e runs). `None` when the room has no durable
row.

### The commit lock (`repos/live/lock.rs`)

`room:{id}:cas-lock` is taken with `rslock::LockManager` (the lock value is 20
random bytes; scripts see it as lowercase hex). Rules:

- **Acquire** waits up to 10 s (`rslock` retries). A busy lock past the wait is
  `Busy`, not a lost race.
- **Heartbeat.** A task extends the TTL (5 s) every 1.67 s while the holder runs.
  A slow SQL commit does not expire the lock. Only a process that stops running
  for longer than the TTL loses it.
- **Token checks.** The commit script refuses (`LockLost`) unless the lock holds
  the caller's token, and `cas_locked` checks the token before its durable write.
- **Release** is `rslock`'s token-checked delete: a holder that outlived its TTL
  cannot delete the lock of the writer that took over.

### `cas_state(room_id, expected, next) -> Result<CasOutcome, RoomStoreError>`

Takes the lock, runs `cas_locked(token, expected, next)`, releases it. Used by
`put_state` and by tests.

### `update_locked(room_id, mutate) -> Result<LockedUpdate<T, E>, RoomStoreError>`

The read-modify-write `room_state_update` uses. Under the lock: `get_state`,
`mutate` on the clone, then `cas_locked` at the fence just read. Outcomes:
`Applied(saved, value)` (or unchanged), `NotFound`, `Refused(E)` (nothing
stored), `Conflict` (the lock or the fence moved: only when a holder outlived its
TTL), `Busy` (the lock stayed busy for the whole wait).

### `cas_locked(room_id, token, expected, next)` (the ordering)

1. The lock still holds `token` (`room_lock_held`). If not: `Conflict` (nothing
   written).
2. `SqlStore::load_room`; absent: `Missing`.
3. `ephemeral_load`; `current = stored.revision` or `0`. If `current != expected`:
   `Conflict(current_state)`. Every commit moves the fence, so an unchanged fence
   means no commit (durable or ephemeral) landed since the caller's read.
4. `load_resolved`; `split(next)`; `item_writes` lists the item keys to write and
   the keys of removed items.
5. `durable_changed = !same_durable(loaded, next)`. Nothing durable, no item key,
   and the ephemeral half unchanged: `Applied(next)` with no write.
6. If the durable half changed: `begin_room_commit` opens one write transaction
   (`BEGIN IMMEDIATE` on SQLite, plain `BEGIN` on Postgres), and
   `update_durable_in` writes the durable row inside it, fenced on
   `rooms.revision` as read in step 2. A lost fence rolls back: `Conflict`.
7. `ephemeral_commit(token, fence = stored.map(|_| expected), ephemeral with
   revision expected + 1, items)`: one Valkey script that checks the token first,
   then the fence, then writes the state and item keys. A refusal (`LockLost`,
   `FenceMismatch`) rolls the transaction back: `Conflict`, nothing written on
   either side. A Valkey error rolls back and is an error. A commit with no
   durable change has no transaction and writes no SQL.
8. `COMMIT`. A failure here, after the script applied, restores the prior live
   half and the prior resolved values with one more script under the same token
   (`restore_live`), then returns the error. If the restore is refused or fails,
   it is logged and Valkey stays ahead of SQL (see the edge below).
9. `RoomState::merge(durable, ephemeral, resolved)`, publish, `Applied(saved)`.

### Ordering guarantees and the open edges

- Two commits on one room never interleave (the lock). A stale holder cannot
  write Valkey state (the script's token check), and its durable write is fenced
  on the row revision it read, so it cannot overwrite a durable commit that
  landed after.
- The SQL write and the script share one transaction, so a holder that stalls
  past the lock TTL after the script still commits its durable half: the
  transaction, not the lock, holds the change open. Its `COMMIT` does not depend
  on the lock. A writer that takes the lock in the meantime blocks on the SQL
  write lock (or the row lock), then fails its own fence on `rooms.revision`.
- A read that straddles a commit is retried (`get_state` re-reads the fence
  after the row), so a caller cannot build its write on a torn read.
- **Window, by design:** between step 7 and step 8 a reader merges the new live
  half with the old durable row. The window lasts as long as the transaction is
  open (milliseconds, or longer if the holder stalls). A reader that needs the
  two halves to agree must read after the commit returns.
- **Remaining edge:** a `COMMIT` that errors after the script applied. The
  restore in step 8 puts the live half back when it can. When the restore is
  refused or fails, Valkey stays ahead of SQL. The next commit reads the old
  durable row, so it cannot repair this. The orphan resolved keys stay until the
  room is removed, and the caller already has the error. The restore covers the
  common case (a connection lost at `COMMIT` with Valkey up). A lead decision
  would add a repair journal if the two stores' failures need to be covered
  together.

### Contention and the retry budget

`room_state_update` runs `update_locked`, so concurrent writers queue on the lock
rather than race. The 8-attempt budget (`ROOM_STATE_CAS_MAX_ATTEMPTS`) counts
only `Conflict` and `Busy`, which normal contention does not produce. A test runs
16 writers on one room and checks that all apply.

### `put_state(state) -> Result<(), RoomStoreError>`

A room with a durable row: `cas_state` at the stored revision (a conflict is an
error). A room without one: `insert_durable`, then `ephemeral_put` (revision
1), then the non-pending item keys, then publish. Used by tests and by the
write-back helpers that bypass the mutation loop.

### `publish(&self, state)`

Best effort: `PUBLISH room:{id}:state` with `state_publish_payload`. Failure
logs a warning with the room id redacted.

### `subscribe_room_state(room_id)`

Opens `state_pubsub` and `SUBSCRIBE`s the prefixed `room:{id}:state` channel.
The receive loop lives in `crates/realtime/src/hub/room_cache.rs`.

### Identity hashes

| Method | Command | Key |
| --- | --- | --- |
| `set_identity_hash(room_id, user_id, hash)` | `HSET` | `room:{id}:identity` field `user_id` |
| `identity_hash(room_id, user_id)` | `HGET` | same |
| `room_exists(room_id) -> Result<bool, RoomCheckError>` | `GET` | `room:{id}:state` present |

`room_exists` answers from the Valkey live key, not the SQL row, and maps a
store failure to `RoomCheckError::Store` (fail closed).

## `repos/live/slug.rs`

| Method | Behaviour |
| --- | --- |
| `claim_slug(slug, state_json)` | Delegates to `claim_record` |
| `claim_record(slug, state_json)` | Parses `RoomState`, forces `room_id = slug`, splits. (1) `insert_durable`: the unique slug is the exclusive claim; `false` returns `Ok(false)`. (2) `ephemeral_put` plus the non-pending item keys. (3) `SADD room:index`. A failure after (1) calls `undo_claim` |
| `release_claim(slug)` | `DEL room:{slug}:identity`, then `release_room_slug` (index member and state key), then `delete_durable` last. The SQL row is the claim: a release that fails partway keeps the slug claimed, and a new owner never inherits a stale identity hash |
| `slug_indexed(slug)` | `SISMEMBER room:index slug`. Test support only (`cfg(any(test, feature = "test-helpers"))`) |

## `repos/live/sweep.rs`

| Method | Behaviour |
| --- | --- |
| `delete_keys(keys)` | `DEL` each key in order; absent keys ignored |
| `take_room_previews(room_id)` / `take_room_media(room_id)` | Atomic index sweeps (`SWEEP_PREVIEWS_SCRIPT`, `SWEEP_MEDIA_SCRIPT`) |
| `remove_from_index(room_id, owner)` / `remove_from_pending(room_id)` | Index and pending-prune members |

`crates/realtime/src/room/lifecycle/delete/mod.rs::remove_room_data` uses
these. It deletes `room:{id}:state`, `room:{id}:identity`, every
`room:{id}:resolved:{item}` of the loaded playlist, and the media and preview
keys named by the sweep indexes.

## Pub/sub payload (`publish.rs`)

`state_publish_payload` serialises the whole `RoomState` with
`{"revision": N, "state": {...}}`. Above `STATE_PUBLISH_MAX_BYTES` (64 KiB) or
on a serialisation failure it sends `"state": null`, and subscribers fetch the
record with one `GET`.

## Sequence: `cas_state` for a resolver write

```mermaid
sequenceDiagram
  participant C as Caller (resolve)
  participant L as LiveRoomsRepo
  participant S as SQL
  participant V as Valkey
  C->>L: cas_state(room, expected, next)
  L->>S: load rooms row and children
  L->>V: GET room:id:state (fence)
  V-->>L: stored revision
  alt fence moved
    L-->>C: Conflict(current)
  else fence matches
    L->>V: MGET room:id:resolved:* (loaded items)
    L->>S: same_durable? no (durable fields changed), so the transaction writes the room row
    L->>V: EVAL commit (fence, state JSON, item key SET)
    alt fence lost in script
      V-->>L: {0, current}
      L-->>C: Conflict(current)
    else applied
      V-->>L: {1, new}
      L->>V: PUBLISH room:id:state
      L-->>C: Applied(saved)
    end
  end
```

## State machine: `CasOutcome`

```mermaid
stateDiagram-v2
  [*] --> LoadRow
  LoadRow --> Missing: no rooms row
  LoadRow --> CheckFence: row found
  CheckFence --> Conflict: ephemeral revision differs
  CheckFence --> NothingToWrite: no durable, item, or ephemeral change
  CheckFence --> CommitDurable: durable fields or item list changed
  CheckFence --> CommitScript: resolved items or ephemeral only
  CommitDurable --> Conflict: rooms.revision moved
  CommitDurable --> CommitScript: durable row committed
  CommitScript --> Conflict: script fence lost
  CommitScript --> Applied: state, items written
  NothingToWrite --> Applied
  Applied --> [*]
  Conflict --> [*]
  Missing --> [*]
```
