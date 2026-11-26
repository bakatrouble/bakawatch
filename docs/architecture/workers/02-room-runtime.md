# 02 — Room runtime: ticker and state subscriber

Two workers exist per room that has at least one socket: a 250 ms ticker that
emits S2C state, and a Valkey pub/sub subscriber that keeps the room's cached
state fresh. Both are created by the first join and both end when the room
empties.

Files: `crates/realtime/src/hub/ticker.rs`,
`crates/realtime/src/hub/room_cache.rs`.

## Room ticker

### Where it is started

`crates/ws/src/inbound/join.rs` `announce_join`, after the socket has been
recorded in `RoomRegistry` and after the join reply was sent:

```text
sock.rooms.insert(room)
registry.join(room, sock.id, user_id)
ticker::ensure_started(room, state.hub().clone())
fan out the join's room:control (if the backend produced one)
```

`ensure_started` calls `registry.claim_ticker(room)`
(`crates/realtime/src/hub/rooms.rs`), an insert into a `HashSet`:

- `true` — this caller spawns the task.
- `false` — a ticker already runs; nothing happens.

So the ticker is **per room, lazily, started by a join** — never at boot.

### Trigger

`tokio::time::interval(Duration::from_millis(250))` with
`MissedTickBehavior::Delay`. A stalled ticker therefore skips missed ticks
instead of bursting.

### Algorithm

```mermaid
flowchart TD
  A["claim_ticker ok"] --> B["spawn task"]
  B --> C["room_cache.ensure_subscriber"]
  C --> D["interval 250ms"]
  D --> E{"tick"}
  E --> F{"is_draining?"}
  F -->|"yes"| Z["end: TickerClaim drop releases claim"]
  F -->|"no"| G{"registry.is_empty(room)?"}
  G -->|"yes"| X["evict cache, release_ticker_if_empty"]
  X -->|"released"| Y["disarm claim, end"]
  X -->|"a join raced in"| R2["ensure_subscriber, continue"]
  R2 --> E
  G -->|"no"| H{"cache.get(room)"}
  H -->|"None"| E
  H -->|"Some state"| I{"first state seen?"}
  I -->|"yes"| J["baseline structural_revision"]
  I -->|"no"| K
  J --> K{"wait_pending?"}
  K -->|"yes"| L["evaluate buffering wait, CAS write"]
  K -->|"no"| M
  L --> M{"sponsor_pending?"}
  M -->|"yes"| N["evaluate skip, CAS write"]
  M -->|"no"| O
  N --> O{"presence batch due?"}
  O -->|"yes"| P["publish presence:batch"]
  O -->|"no"| Q
  P --> Q{"revision changed?"}
  Q -->|"yes"| R["publish room:control"]
  Q -->|"no"| E
  R --> E
```

Step detail:

1. `room_cache.ensure_subscriber(&room, &state)` runs once before the loop, so
   the cache is being fed while the ticker reads it. The first ticks may still
   find no cached state (`continue`), which costs one interval.
2. Baseline: the first cached state's `structural_revision` is recorded without
   emitting `room:control`, so a join does not produce a redundant control
   frame.
3. Buffering wait (`tick_buffering_wait`): the evaluation runs on a clone
   first; only when it reports a change does the ticker re-run it inside
   `backend.update_room` (a CAS write). A failed write logs at debug and is
   retried on the next tick.
4. SponsorBlock skip (`tick_sponsor`): same copy-then-write shape.
5. `presence:batch`: emitted when `should_emit_presence_batch(now, last_emit)`
   is true — always the first time, then at least 250 ms apart.
6. `room:control`: emitted when `control_changed(last_revision, revision)` —
   i.e. `structural_revision` differs from the last emitted/baselined value.

### Messages it sends

Both go through `Fanout::publish` (in-process `broadcast`, capacity 1024), so
every connected socket receives them and `FanoutEvent::delivers_to`
(`crates/schema/src/shared/fanout.rs`) filters by joined room.

| Message | Constructor | Payload |
|---------|-------------|---------|
| `presence:batch` | `dispatch::presence_batch_event` + `dispatch::s2c::presence_entries` | one entry per participant, ordered by `connected_at` then id |
| `room:control` | `dispatch::control_event` → `RoomControlMessage::structure` | `{roomId, state: {playlist, position, structuralRevision, createdAt}}` — the join/ticker shape, not the playback shape |

No HTTP calls, no pub/sub publishes, no subprocesses.

### Side effects

- Room state writes: `backend.update_room` → `room_state_update`
  (`crates/realtime/src/room/store.rs`) — load, mutate a clone, compare-and-set
  on `revision`, up to `ROOM_STATE_CAS_MAX_ATTEMPTS` (8) attempts. A real
  change increments `revision`, and `LiveRoomsRepo` writes the durable (SQL)
  and ephemeral (Valkey) halves and publishes `room:{id}:state`.
- Action log: `evaluate_wait` and `evaluate_skip` append entries
  (`playback:wait:start`, `playback:wait:end`, `playback.skip`) through
  `append_with_limit`, capped by `room_action_log_limit`.
- Cache: `room_cache.evict(room)` on exit removes the cached state and aborts
  the subscriber.
- Logs: `info` on wait start, `debug` on a failed wait/skip write.
- Metrics: none.

### How it stops

- `state.is_draining()` (set by `hub.drain()`) — checked after each tick.
- `registry.is_empty(&room)` followed by `release_ticker_if_empty` — the last
  socket left the room. The emptiness check and the claim release happen under
  the membership lock (`RoomRegistry::release_ticker_if_empty`), and a join
  takes the same lock before it claims. A join that lands first keeps the
  claim and the ticker runs on; a join that lands after finds the claim free
  and spawns a new ticker. The cache is evicted before the release, and the
  subscriber is restarted when a join raced in.
- A panic in the task: the claim is held by a `TickerClaim` guard
  (`crates/realtime/src/hub/rooms.rs`) that releases it on drop, so the unwind
  frees the claim and a later join spawns a new ticker. The cache subscriber
  is not evicted on a panic; it stays until the room is evicted or the process
  restarts.
- Draining: `TickerClaim` drops after the loop's `evict`, and releases the claim.

On the empty exit, the guard is disarmed after `release_ticker_if_empty`
succeeds, so a newer ticker's claim is not released by the old guard.

### Failure behaviour

| Failure | Effect |
|---------|--------|
| Cached state missing (subscriber not primed) | tick skipped, no write |
| CAS conflict on a wait/skip write | `update_room` retries internally; exhaustion logs at debug |
| Room deleted mid-tick | `update_room` returns `NotFound`, logged at debug, loop continues |
| Fan-out has no receivers | event dropped, no error |

## Room-state subscriber

### Where it is started

`RoomCache::ensure_subscriber`, called from the ticker (and only from there).
It inserts an `AbortHandle` into `subs` keyed by room id; a second call for the
same room returns immediately.

### Trigger

Messages on a Valkey pub/sub channel `room:{id}:state` — one `SUBSCRIBE`
connection per room (`store.live.subscribe_room_state`).

### Algorithm

```mermaid
flowchart TD
  A["task start"] --> B["resync: GET room state, insert if newer"]
  B --> C["subscribe room:id:state"]
  C -->|"error"| D["warn, sleep 1s unless shutdown"]
  D -->|"shutdown"| Z["return"]
  D -->|"timeout"| B
  C -->|"ok"| E["select: shutdown.changed | message"]
  E -->|"shutdown"| Z
  E -->|"stream ended"| F["resync + resubscribe (loop)"]
  F --> B
  E -->|"message"| G{"payload decodes?"}
  G -->|"no"| E
  G -->|"inline state"| H["insert if revision newer"]
  G -->|"revision only"| I["one GET, insert if newer"]
  H --> E
  I --> E
```

- `decode_state_message` (`crates/realtime/src/room/store.rs`) parses
  `{"revision": N, "state": {...} | null}`. A corrupt `state` object decodes to
  `None`, which routes the message to the revision-only path (one GET).
- `insert_newer` ignores any state whose `revision` is `<=` the cached one, so
  out-of-order or duplicate publishes cannot regress the cache.
- A revision mismatch between the envelope and the inline state logs a warning
  and still inserts the inline state.

### Messages it sends

None. It only reads.

### Side effects

- In-memory cache: `RoomCache.states` (`HashMap<room, RoomState>` behind an
  `RwLock`).
- Logs: `warn` on connect failure, malformed payload, and revision mismatch.

### How it stops

- `shutdown.changed()` — normal process drain.
- `RoomCache::evict` aborts the task (called when the ticker exits).
- Dropping the `PubSub` value unsubscribes.

### Failure behaviour

- Subscribe failure: one warning, 1 s sleep (also bounded by shutdown), retry
  forever. There is no backoff growth, so a down Valkey produces one warning
  per second per active room.
- Stream end: resync then resubscribe; the room keeps being served from the
  last cached state in the meantime.

## The evaluations the ticker drives

### Buffering wait

File: `crates/realtime/src/room/playback/wait.rs`.

- Constants: `WAIT_THRESHOLD_MS = 500`, `WAIT_CAP_MS = 30_000`.
- Only `Owner` and `Moderator` participants are waited on
  (`waited_on`), and only when their presence says `loading` with a positive
  `loading_since_ms`.
- `wait_pending` is the cheap gate: a wait is active, or some waited-on viewer
  reports a stall.
- `evaluate_wait`:
  1. Drop `waived` entries whose viewer stopped loading.
  2. If a wait exists but the room is no longer paused, the wait is void: it is
     removed and `playback:wait:end` is logged with reason `cancelled`.
  3. Partition stalled viewers into `ready` (age ≥ 500 ms and not waived) and
     `expired` (age ≥ 30 s).
  4. No wait yet: `start` pauses the room (reanchor first), writes
     `PlaybackWait { since_ms, viewers, capped }`, bumps the revision and logs
     `playback:wait:start`.
  5. Wait running: `update` adds expired viewers to `capped`. If nobody is
     ready, `end_resumed` resumes playback from the frozen position, optionally
     writes a `stall_notice` for capped viewers, bumps and logs
     `playback:wait:end` with reason `resumed` or `capped`. If the viewer set
     and capped set are unchanged, nothing is written.
- A user play/pause ends the wait through `wait::end_for_user`, which is called
  from the play/pause command path, not from the ticker.

### SponsorBlock skip

File: `crates/realtime/src/room/playback/sponsor.rs`, `SKIP_GRACE_MS = 2000`.

- `sponsor_pending` gates on the room enabling SponsorBlock and the current
  item carrying segments.
- `evaluate_skip` computes the projected playhead
  (`projected_ms`, frozen while paused, capped at the item duration), then:
  1. Drops `cancelled` entries the playhead has moved back before, so a
     rewound segment is skippable again.
  2. With the room paused, no segment is active: a pending skip is cleared.
  3. Inside a skippable, uncancelled segment: a new segment writes
     `PendingSkip { start_ms, end_ms, category, since_ms }`; the same segment
     older than the grace fires.
  4. Firing seeks the room to the segment end (`apply_seek_logged`), logs
     `playback.skip`, and records `last_skip` for undo.
  5. `store` keeps `playback.sponsor` as `None` when pending, cancelled and
     last skip are all empty, so rooms without activity serialize as before.
- `cancel` and `undo` are command handlers, not ticker work.

## What has no sweeper

Two ephemeral fields have no server-side expiry worker:

- Shared pointers: `apply_cursor_point` prunes pointers older than
  `CURSOR_POINT_TTL_MS` (3 s) on every accepted `cursor:point`, but no timer
  prunes them when no frames arrive. The client fades them out on its own
  clock (see [06](06-web-client.md#remote-pointer-ticker)).
- Seek preview: `playback.seek_preview` is cleared only by an
  `active: false` message; no timer or state check removes a stale entry.

Neither is written by the ticker.
