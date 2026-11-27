# 04 — Reclaim and sweep tasks

Three process-wide timer tasks start in `src/main.rs` and stop on the shared
shutdown watch. The third, the owner prune, is described at the end of this
page. Both act on state nobody asked for: leases whose holder died,
and temporary rooms that stayed empty.

| Task | Spawn fn | Interval | Shutdown |
|------|----------|----------|----------|
| Resolve-lease reclaim | `spawn_resolve_reclaim` → `bakawatch_media::ytdlp::spawn_reclaim_task_with_shutdown` | `reclaim_interval_ms(YTDLP_TIMEOUT_MS)` | `hub.shutdown_watcher()` |
| Temporary-room sweep | `spawn_room_sweep` → `bakawatch_realtime::room::lifecycle::sweep::spawn_sweep_task_with_shutdown` | `REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS` (default 600) | `hub.shutdown_watcher()` |
| Owner prune | `spawn_owner_prune` → `bakawatch_realtime::room::lifecycle::prune::spawn_prune_task_with_shutdown` | 5 s (`PRUNE_PASS_INTERVAL`) | `hub.shutdown_watcher()` |

## Derived timings

`crates/store/src/repos/leases.rs`:

```text
lock_heartbeat_ttl_secs(ms) = clamp(ceil(ms / 2000) + 5, 10, 30)
reclaim_interval_ms(ms)     = max(5000, lock_heartbeat_ttl_secs(ms) * 500)
```

With the default `MEDIA__YTDLP_TIMEOUT_MS = 30000`: TTL 20 s, reclaim interval
10 s. Across the configured range the interval stays between 5 s and 15 s.

## Resolve-lease reclaim

Files: `crates/media/src/ytdlp/reclaim.rs` (the loop and the pass),
`crates/realtime/src/resolve/reclaim.rs` (what to do with one abandoned item).

### Where it is started

`src/main.rs` `spawn_resolve_reclaim`, after `RoomHub` exists and before
`sweep`:

```text
interval = bakawatch_realtime::resolve::reclaim::reclaim_task_interval(ws_config)
bakawatch_media::ytdlp::spawn_reclaim_task_with_shutdown(
    store, interval, hub.shutdown_watcher(), |room, item| handle_abandoned_resolve_live(...))
```

The handler closure clones the store and `WsConfig` per call, so the task holds
nothing that a later rebuild could replace.

### Trigger

Timer only. The first pass runs immediately at start, then one pass per
interval.

### Algorithm — the loop

```mermaid
flowchart TD
  A["loop"] --> B{"shutdown.borrow()?"}
  B -->|"yes"| Z["break, task ends"]
  B -->|"no"| C["reclaim_abandoned_resolves"]
  C -->|"Ok with abandoned>0"| D["info: scanned, abandoned"]
  C -->|"Err"| E["warn: pass failed"]
  C -->|"Ok with 0"| F["quiet"]
  D --> G{"select shutdown.changed | sleep(interval)"}
  E --> G
  F --> G
  G -->|"shutdown"| Z
  G -->|"slept"| A
```

The flag is checked before each pass and while sleeping, so a pass can be
skipped and a sleep can be cut short.

### Algorithm — one pass

`reclaim_abandoned_resolves`:

```mermaid
flowchart TD
  A["SMEMBERS media:ytdlp:pending-resolves"] --> B["for each member"]
  B --> C{"parses as room TAB item?"}
  C -->|"no"| D["untrack member, dropped_malformed++"]
  C -->|"yes"| E{"lease key exists?"}
  E -->|"yes"| F["skip: holder alive"]
  E -->|"no"| G["abandoned++, call handler"]
  G --> H{"decision"}
  H -->|"Requeued"| I["requeued++"]
  H -->|"MarkedError"| J["marked_error++"]
  H -->|"Dropped"| K["dropped++"]
  I --> L["untrack member"]
  J --> L
  K --> L
  D --> B
  F --> B
  L --> B
```

- The SET is `media:ytdlp:pending-resolves`; members are `room\titem`
  (`encode_pending_member`). Liveness is the separate lease key
  `media:ytdlp:resolve-lease:{room}:{item}`; a member whose key is gone lost its
  holder.
- Every handled member leaves the SET, whatever the decision: the pass never
  retries the same member.

### Algorithm — one abandoned item

`crates/realtime/src/resolve/reclaim.rs` `handle_abandoned_resolve_live` →
`handle_abandoned_resolve` with the live resolver and mint:

```mermaid
flowchart TD
  A["get_state(room)"] -->|"missing"| Z1["Dropped"]
  A -->|"error"| Z2["MarkedError"]
  A -->|"state"| B{"item exists?"}
  B -->|"no"| Z1
  B -->|"yes"| C{"ingestStatus == resolving?"}
  C -->|"no"| Z1
  C -->|"yes"| D["run_resolver (cached path) + mint"]
  D -->|"ok"| E["apply_resolved"]
  D -->|"error"| F["apply_resolve_error reason resolve_abandoned"]
  E -->|"refused"| Z2
  E -->|"applied"| G["put_state"]
  F --> G
  G -->|"save error"| Z2
  G -->|"saved"| H["Requeued or MarkedError"]
```

- Unlike the stale refresh, the re-run uses `run_resolver` (the cached path), so
  a cached extract may be reused.
- The item error reason is the constant `RESOLVE_ABANDONED`
  (`"resolve_abandoned"`).
- The decision names are historical: `Requeued` means "resolved and saved", not
  "put back on the resolve queue". Nothing is enqueued.

### Messages it sends

The task publishes nothing to the fan-out. `put_state` publishes
`room:{id}:state` on Valkey pub/sub, which the room's subscriber applies to the
cache ([02](02-room-runtime.md#room-state-subscriber)); the ticker then emits
`room:control` on the next tick because the playlist changed. So clients
learn about a reclaimed item indirectly, at tick latency, and only while the
room has an active ticker.

### Side effects

| Kind | Detail |
|------|--------|
| Valkey SET | member removed with `SREM` (`UNTRACK_SCRIPT`) |
| Valkey keys | lease key is written by the resolve path; the pass only reads it and never deletes an expired key |
| Room state | CAS-free `put_state` (load-modify-write in the handler) |
| Action log | `apply_resolve_error` appends its entry |
| Logs | `info` per pass with abandoned work, `warn` on pass failure and on failed loads/saves |

### How it stops

`shutdown.changed()` before a pass or during the sleep; each pass runs to
completion first. There is no mid-pass cancellation.

### Failure behaviour

- A failed pass (`Ok` with an error from Valkey) logs one warning and the next
  tick retries. There is no partial-progress bookkeeping, so members handled
  before the error stay handled.
- A failed handler step still removes the member from the SET, so an item that
  could not be re-resolved is not retried by a later pass; it stays
  `resolving` until something else touches it.
- The pass has no timeout beyond each store call's own bound
  (`STORE__VALKEY_OP_TIMEOUT_MS`).

### Dormant companion

`crates/media/src/ytdlp/reclaim.rs` also exports `spawn_reclaim_task` without a
shutdown receiver. The binary uses the shutdown variant; the other has no
caller.

## Temporary-room sweep

File: `crates/realtime/src/room/lifecycle/sweep.rs`.

### Where it is started

`src/main.rs` `spawn_room_sweep`, passing `hub.registry().clone()` as the
socket-liveness source:

```text
spawn_sweep_task_with_shutdown(
    store, Duration::from_secs(temp_room_sweep_interval_secs),
    hub.shutdown_watcher(),
    || registry.live_rooms())
```

### Trigger

Timer. First pass immediately, then every `TEMP_ROOM_SWEEP_INTERVAL_SECS`
(default 600 s; validated 60..86400 by the root crate).

### Algorithm

```mermaid
flowchart TD
  A["loop"] --> B{"shutdown?"}
  B -->|"yes"| Z["break"]
  B -->|"no"| C["live = registry.live_rooms()"]
  C --> D["sweep_once(now, is_live)"]
  D -->|"Err"| E["warn"]
  D -->|"Ok"| F["log counts"]
  E --> G{"select shutdown | sleep(interval)"}
  F --> G
  G -->|"shutdown"| Z
  G -->|"slept"| A
```

One pass (`sweep_once`):

```mermaid
flowchart TD
  A["cutoff = now - 24h"] --> B["SQL: sweep_candidates(cutoff)"]
  B --> C["for each candidate"]
  C --> D{"permanent or room has sockets?"}
  D -->|"yes"| C
  D -->|"no"| E["GET live state"]
  E -->|"missing"| F["remove registry row, count as kept"]
  E -->|"error"| Z["abort pass: Store error"]
  E -->|"state"| G{"sweepable?"}
  G -->|"no"| C
  G -->|"yes"| H["remove_room_data"]
  H --> I["remove registry row, deleted++"]
  I --> C
```

- `sweepable` is pure: not permanent (slug rule), no participants, and
  `empty_since` present with an age of at least
  `TEMP_ROOM_EMPTY_TTL_MS` (24 h). A record without `empty_since` is kept.
- The registry is SQL (`RoomsRepo`); the live recheck is Valkey, which is
  canonical. A room that gained a user after the registry write is kept.
- `remove_room_data` (`crates/realtime/src/room/lifecycle/delete/mod.rs`)
  deletes, in one `delete_keys` call: the state JSON, the identity hash, the
  presence hash, plus every local-media meta/block key and playlist-preview key
  collected from the room's index sets. It then deletes the room's viewer
  capabilities, removes the room from `room:index` (freeing the slug) and from
  removes it
  from `room:pending-prunes`, and finally removes the SQL registry row.
- Passes are idempotent: re-running over the same registry deletes nothing new.

### Messages it sends

None. Deletion through `DELETE /api/rooms/{id}` is the path that fans out
`room:deleted`; the sweeper runs only for rooms with no members, so it
announces nothing. Sockets that join such a room in the same window see
`room_not_found` from the join path instead.

### Side effects

| Kind | Detail |
|------|--------|
| SQL | `rooms.sweep_candidates(cutoff)` reads; `remove_room` deletes registry rows (also for stale rows whose live state is gone) |
| Valkey | room state, identity, presence, local-media keys and blocks, previews, viewer capabilities, `room:index`, owner index, `room:pending-prunes` |
| Logs | `info` when any room was deleted (`checked`, `deleted`), `debug` when nothing was; a per-room `debug` with a redacted id |
| Metrics | none |

### How it stops

`shutdown.changed()` before a pass or during the sleep. No work is cancelled
mid-pass; a pass in flight finishes first.

### Failure behaviour

- A registry read failure or a store failure aborts the whole pass
  (`SweepError::Registry` / `SweepError::Store`) with one warning. Rooms already
  deleted in that pass stay deleted; the next tick retries the rest.
- A room whose live state vanishes between the candidate read and the recheck
  is cleaned from the registry instead of being deleted, which costs no
  deletion count.
- A candidate row whose durable rows do not decode (a bad enum text, a negative
  count) is skipped with a warning inside `SqlStore::sweep_candidates` and never
  enters the candidate list, so it is re-read and re-warned on every pass and
  never deleted. The single-room read reports the same row as an error.

## Owner prune (succession)

File: `crates/realtime/src/room/lifecycle/prune.rs`. Started from `src/main.rs`
`spawn_owner_prune` with `ws_config.room_action_log_limit`, on the shared
shutdown watch. Not part of the temporary-room sweep: ownership moves, rooms
are not deleted.

### Trigger

- Queue: the last connected owner's socket leaves (`RoomHub::note_participants_left`
  keeps the owner's role as an offline entry). `schedule_owner_prune` writes
  `room:pending-prunes` with the deadline `now + 60 s`. A join into a room with
  no connected owner queues the same deadline.
- Timer: the first pass runs at start, then every 5 s (`PRUNE_PASS_INTERVAL`).

### One pass (`prune_once`)

1. `pending_prunes_due(now, 100)`: room ids with deadline at or before now.
2. Per room: no state, or a connected owner is present again → dequeue.
3. No successor (`promote_successor` finds no connected moderator or guest) →
   dequeue, nothing changes.
4. Otherwise `promote_successor` on a copy, written with `cas_state` on the
   revision read at step 2. The successor (the oldest connected moderator, else
   the oldest connected guest) gets the `Owner` role, and the log entry
   `participant.role` (target = successor, role = `owner`, no actor) is part of
   that write. On success → dequeue. On a CAS conflict the room stays queued and
   is judged again on the next pass.

### Side effects

| Kind | Detail |
|------|--------|
| Valkey ZSET | `room:pending-prunes` ZADD on the last connected owner's departure (or a join into an ownerless room), ZRANGEBYSCORE and ZREM per pass |
| Valkey state | participant roles, `generation`, action log, via the CAS |
| SQL | none: the successor is picked from the room record |
| Logs | `info` when an owner was promoted; `warn` on a failed pass |
