# Background work reachable from HTTP

What an HTTP request can start, and what the server runs on timers regardless. Everything
here lives in `crates/realtime`, `crates/media`, or the binary.

Two things the HTTP API does **not** do: it never creates rooms (creation is the WS
`room:join` flow in `crates/realtime/src/dispatch/store_join.rs`), and it never uploads media
(`POST /api/media/local` is a fixed `410`).

## 1. The paced resolve queue (imports)

`RoomHub` owns one `ResolveQueue<ResolveJob>` for the whole process
(`crates/realtime/src/hub/mod.rs`, `crates/realtime/src/resolve/queue.rs`). It is an
unbounded mpsc channel plus a single worker started by `spawn_resolve_queue` with
`REALTIME__RESOLVE_QUEUE_DELAY_MS` as the pace. The worker runs one job at a time, in arrival
order, and starts each job at least `delay` after the previous one started; a slow job that
already overran the delay adds no extra wait. `with_serve_config` restarts the worker so the
configured delay applies.

Enqueued by `POST /api/rooms/{id}/playlist/import` (and only there): after the head resolves
synchronously, `import_preview` enqueues one job per remaining `is_lazy_remote()` item
(`crates/realtime/src/playlist/rest/mutation.rs`).

`ResolveJob {store, fanout, serve, room, actor, item_id}` and the worker are in
`crates/realtime/src/hub/playlist.rs`:

1. `run_resolve_job` → `resolve::live::finish_playlist_resolve`;
2. that calls `resolve::first_play::resolve_item_once`:
   - re-load the room; skip when the item is gone or no longer `resolving`;
   - take the resolve lease `media:ytdlp:resolve-lease:{room}:{item}` with `SET NX`
     (`store.leases.try_acquire`), the single-flight guard; the loser skips;
   - run the resolver closure (`run_resolver`), mint every URL (`prepare_outcome`, before the
     write), apply the outcome (`apply_prepared`, inside the fenced write), save, release the
     lease; the extract itself runs under the URL lock
     `media:ytdlp:lock:{sha256(url)}`; the lease is tracked in
     `media:ytdlp:pending-resolves` so a crash is reclaimed (section 4);
3. the saved room is published as `room:snapshot`; an error event goes to the actor alone
   (`FanoutEvent::room_target`) when the actor is known, otherwise to the room;
4. `duration_job_for` and `thumbnail_job_for` decide whether probes are needed;
   `spawn_background_jobs` runs them (section 2).

A resolve lease is reused for the synchronous add/retry path too: `finish_resolve` runs
`resolve_item_once` through the same helper, so a queued job and a concurrent retry cannot
both resolve the same item.

```mermaid
flowchart LR
  I["import REST"] --> Q["resolve queue delay"]
  Q --> W["worker"]
  W --> F["resolve_item_once"]
  F --> L{"lease SET NX"}
  L -- held --> S["skip"]
  L -- free --> R["resolver plus mint"]
  R --> P["fenced CAS write"]
  P --> Sn["room:snapshot"]
  R --> D["duration probe"]
  D --> T["thumbnail job"]
```

## 2. Duration probe and thumbnail generation

Both are spawned after a resolve, as one `tokio` task per resolved item, and both fan out a
`room:snapshot` when they change the item (`crates/realtime/src/hub/playlist.rs`,
`crates/realtime/src/resolve/duration.rs`, `crates/realtime/src/resolve/thumbnail.rs`).

Duration probe:

- `duration_job_for` returns a job only when the item is `ready`, has no known
  `durationSeconds`/`durationMs`, is not live, and its `playableUrl` is a direct upstream
  `http(s)` URL (relay items carry a same-origin `/api/media/proxy/...` URL that ffprobe must
  not read).
- `run_duration_job` runs one bounded `probe_duration` (ffprobe) and persists the value
  through `playlist::player_writeback::item_duration` — the same write path as the client's
  `playlist:item:duration` write-back. Failure is a no-op.
- The thumbnail job is rebuilt from the probe's saved state when the probe landed.

Thumbnail:

- `thumbnail_job_for` returns a job only when the item is `ready`, carries no thumbnail yet,
  and has a fetchable direct `playableUrl`.
- `run_thumbnail_job` uses `ThumbnailCache::shared()`, takes a per-key single-flight guard,
  generates at most one JPEG (embedded cover art first, else one frame at
  `offset_secs(duration)`), and stores it at `<cache dir>/<sha256(source_url)>.jpg`.
- `apply_thumbnail_result` stamps `thumbnailUrl: /api/thumbnails/{key}` on the item and bumps
  the live revision; the job then persists through the fenced room update and the
  caller publishes the snapshot.
- The file is served by `GET /api/thumbnails/{key}` (see [media.md](media.md)).

## 3. Stale-upstream refresh (media proxy `409`)

`GET /api/media/proxy/{token}` answers `409 upstream_expired` when upstream returns
401/403/404/410, and calls the injected `StaleRefreshHook`
(`crates/media/src/proxy/handler.rs`). The production hook is
`bakawatch_realtime::resolve::stale_refresh::StaleRefresh::live`
(`crates/api/src/routes/media/proxy.rs`).

- `on_stale_upstream` requires both `room_id` and `media_id` on the token payload; a payload
  without them never refreshes (the `409` stands).
- A per-`(room, item)` cooldown of 60 s (`STALE_REFRESH_COOLDOWN_MS`) is kept in a bounded
  in-process map (`STALE_REFRESH_TRACKED_MAX` = 1024); a second stale answer inside the
  window starts nothing.
- The refresh runs in a spawned task, so the `409` returns immediately:
  1. load the room state; find the item and its `source_url`; skip when gone/empty;
  2. re-resolve with `run_resolver_uncached` (the yt-dlp Valkey cache is bypassed, because a
     cached extract returns the same expired URLs); extracts still take the URL lock, but
     waiters have no cache hit to fall back on;
  3. re-load the room and skip when the item's `source_url` changed meanwhile;
  4. mint every URL (`mint_resolved`) and apply `apply_resolved`; save with
     the fenced CAS write;
  5. publish `room:snapshot`.
- Any failure leaves the item untouched; the next stale answer after the cooldown retries.

## 4. Abandoned-lease reclaim (startup timer)

`src/main.rs:spawn_resolve_reclaim` calls
`bakawatch_media::ytdlp::spawn_reclaim_task_with_shutdown` with
`reclaim_task_interval(ws_config)` = `reclaim_interval_ms(YTDLP_TIMEOUT_MS)` (lock heartbeat
TTL × 500, at least 5 s). Each pass (`crates/media/src/ytdlp/reclaim.rs`):

1. read `media:ytdlp:pending-resolves` (`store.leases.pending_members`);
2. drop malformed members;
3. skip members whose lease key `media:ytdlp:resolve-lease:{room}:{item}` still has an owner;
4. for each abandoned member call `handle_abandoned_resolve_live`
   (`crates/realtime/src/resolve/reclaim.rs`): load the room; an item still `resolving` is
   re-resolved with the normal resolver plus mint and saved (decision `Requeued`), a failed
   re-run marks the item `error` with reason `resolve_abandoned` (`MarkedError`), anything
   else is dropped;
5. `SREM` the member from the set.

This task is spawned once at startup, not per request; it is listed here because it is the
recovery path for the resolve leases that HTTP playlist adds and imports take.

## 5. Temporary-room sweep (startup timer)

`src/main.rs:spawn_room_sweep` runs
`bakawatch_realtime::room::lifecycle::sweep::spawn_sweep_task_with_shutdown` every
`REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS` (default 600 s). A pass
(`crates/realtime/src/room/lifecycle/sweep.rs`):

1. `store.rooms.sweep_candidates(now - 24 h)` — SQL registry rows that look empty long
   enough;
2. for each, re-read the canonical live state and apply `sweepable`: not permanent, no
   participants, `empty_since` at least 24 h old;
3. skip rooms that still have live sockets (`registry.live_rooms()` is injected per pass);
4. delete with the same `remove_room_data` used by `DELETE /api/rooms/{id}`, then remove the
   registry row;
5. a registry row whose live state is gone is removed from the registry without counting as a
   deletion.

Sweeps log counts only, never slugs.

## Timers and pacing summary

| Work | Started by | Cadence / delay |
|------|-----------|-----------------|
| `ResolveQueue` worker | `RoomHub::new` / `with_serve_config` | one job at a time, `REALTIME__RESOLVE_QUEUE_DELAY_MS` between starts |
| Duration probe + thumbnail | each applied resolve | once per item, no retry |
| Stale refresh | proxy `409` | per `(room, item)`, 60 s cooldown |
| Reclaim | binary startup | `reclaim_interval_ms(YTDLP_TIMEOUT_MS)`, ≥ 5 s |
| Room sweep | binary startup | `REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS`, default 600 s |

Not background work, for completeness: the login throttle is evaluated inline in
`POST /api/auth/login`, and `POST /api/media/check` runs its resolver inline.
