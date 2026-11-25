# 03 — Resolve workers

The path from "a playlist item needs metadata" to "a snapshot the room sees".
It contains one long-lived channel consumer, two kinds of per-job task, and one
hook that spawns on a proxy response.

```mermaid
flowchart LR
  CMD["playlist command (WS or REST)"] --> RQ["resolve queue enqueue"]
  RQ --> QW["queue worker"]
  QW --> JOB["run_resolve_job"]
  JOB --> RES["resolve_item_once (lease + yt-dlp)"]
  RES --> SNAP["publish room:snapshot / room:error"]
  JOB --> BG["spawn_background_jobs"]
  BG --> DUR["duration probe (ffprobe)"]
  DUR --> THUMB["thumbnail (ffmpeg)"]
  DUR --> SNAP2["publish stamped snapshot"]
  THUMB --> SNAP2
  PROXY["media proxy 401/403/404/410"] --> STALE["stale refresh task"]
  STALE --> SNAP3["publish refreshed snapshot"]
```

## Resolve queue worker

File: `crates/realtime/src/resolve/queue.rs`, spawned by
`crates/realtime/src/hub/mod.rs` `spawn_resolve_queue`.

### Where it starts

- `RoomHub::new` calls `spawn_resolve_queue(&serve)` with the default
  `WsConfig` (`test_config`).
- `RoomHub::with_serve_config(serve)` immediately calls it again with the real
  config, replacing `self.resolve_queue`. Replacing drops the only sender of
  the first worker, so that worker drains whatever it already holds and exits.
  In production this happens once, right after `RoomHub::new` in
  `src/main.rs`.

### Trigger

`mpsc::unbounded_channel::<ResolveJob>()`. Producers call
`hub.resolve_queue().enqueue(job)` from two places:

- `crates/realtime/src/hub/playlist.rs` `run_playlist_command`, when the
  command's outcome is `SyncOutcome::Resolve` (a lazy remote item selected by
  `playlist:advance`; adds and retries reach the same function).
- `crates/realtime/src/playlist/rest/mutation.rs`, after an import: one job per
  item the import left `is_lazy_remote()`, so imported entries resolve in the
  background rather than during the HTTP request.

### Algorithm

```mermaid
flowchart TD
  A["recv job"] -->|"None"| Z["worker ends"]
  A -->|"Some job"| B["started = Instant::now"]
  B --> C["run(job).await (to completion)"]
  C --> D{"elapsed < delay?"}
  D -->|"yes"| E["sleep(delay - elapsed)"]
  D -->|"no"| A
  E --> A
```

- Pacing is start-to-start, process-wide, `resolve_queue_delay_ms`
  (`REALTIME__RESOLVE_QUEUE_DELAY_MS`, default 5000, `0` disables pacing).
- Jobs run one at a time in arrival order. A job that overran the delay adds no
  extra wait.
- An item arriving at an idle queue finds the previous sleep already elapsed,
  so it starts immediately. There is no separate fast path.

### Messages it sends

None directly. The job body (`run_resolve_job`) publishes.

### Side effects

Whatever the job does, plus a `warn` when `enqueue` fails:
`"resolve queue worker stopped; queued resolve dropped"`. That warning is the
only observable sign that the worker is gone.

### How it stops

The `while let Some(job) = rx.recv().await` ends when every sender is dropped.
The only sender lives in `RoomHub.resolve_queue`, so the worker ends when the
hub is dropped — after `serve_app` returns. The process then exits; a job in
flight is cancelled by runtime shutdown and nothing awaits it.

### Failure behaviour

- `run` is awaited inline, so a panic in the job body panics the worker task.
  Every later `enqueue` then logs the warning above and the job is lost. There
  is no catch, restart, or supervisor.
- There is no timeout at the queue level; time bounds live inside the job
  (`YTDLP_TIMEOUT_MS`, the 15 s ffprobe budget, the 25 s ffmpeg budget).
- The queue is unbounded, so a burst of adds never blocks a socket handler; it
  only lengthens the backlog.

## Resolve job body

File: `crates/realtime/src/hub/playlist.rs` `run_resolve_job`, calling
`crates/realtime/src/resolve/live.rs` `finish_playlist_resolve` →
`crates/realtime/src/resolve/first_play.rs` `resolve_item_once`.

### Algorithm

```mermaid
flowchart TD
  A["finish_playlist_resolve"] --> B["get_state(room)"]
  B -->|"missing / error"| S["Skipped or Failed"]
  B --> C{"item is lazy remote?"}
  C -->|"no"| S
  C -->|"yes"| D["try_acquire lease SET NX ttl"]
  D -->|"held / error"| S
  D -->|"acquired"| E["track_pending member, ttl*2"]
  E --> F["resolve url through T19 pipeline"]
  F --> G["mint all URLs (S05) and apply to item"]
  G --> H["put_state (durable + ephemeral + publish)"]
  H --> I["release lease, untrack member"]
  I --> J{"saved?"}
  J -->|"yes"| K["Applied: build snapshot + duration/thumbnail jobs"]
  J -->|"no"| S
  K --> L["spawn_background_jobs if any"]
  L --> M["publish each event"]
```

Key facts:

- The single-flight guard is the Valkey key
  `media:ytdlp:resolve-lease:{room}:{item}`, taken with `try_acquire`
  (`SET NX` + TTL), **without** a heartbeat on this path. The TTL is
  `lock_heartbeat_ttl_secs(ytdlp_timeout_ms)`
  (`crates/store/src/leases.rs`): `ceil(timeout_ms/2000)+5`, clamped to 10–30 s.
  A resolve running longer than that leaves the key expired while the work
  continues; the reclaim pass (see [04](04-reclaim-and-sweep.md)) can then see
  the member as abandoned.
- `track_pending` adds `room\titem` to `media:ytdlp:pending-resolves` with a
  TTL of twice the lease TTL, using the `TRACK_SCRIPT` Lua (SADD + EXPIRE).
- The resolver is `run_resolver` → `resolve_with`: builds a `YtDlp` (which opens
  the crate's `cache-redis` backend against `VALKEY_URL`), runs
  `resolve_media_source` through the egress proxy, then `enrich_resolved`
  against SponsorBlock.
- The lease is released and the member untracked after the save attempt, on
  both the success and the failure path, before `ResolveOnce` is returned.

### Messages it sends

`room_event` classifies each final event by type:

| Event | Route |
|-------|-------|
| `room:error` | `FanoutEvent::room_target(room, actor, …)` — the acting user's sockets only |
| `room:snapshot` | `FanoutEvent::room(room, …)` — every member |
| anything else | room-wide |

## Duration and thumbnail background jobs

File: `crates/realtime/src/hub/playlist.rs` `spawn_background_jobs`.

One `tokio::spawn` per resolve that produced a duration or thumbnail job. The
task runs the duration probe first, then derives/reuses the thumbnail job, so
the frame offset can use the probed duration.

```mermaid
flowchart TD
  A["spawn task"] --> B{"duration job?"}
  B -->|"yes"| C["run_duration_job: gate URL, ffprobe, stamp via CAS"]
  C -->|"saved"| D["publish snapshot; rebuild thumbnail job from saved state"]
  C -->|"None"| E["keep resolve-time thumbnail job"]
  B -->|"no"| E
  D --> F{"thumbnail job?"}
  E --> F
  F -->|"yes"| G["run_thumbnail_job: single-flight, cache hit, ffmpeg, stamp via CAS"]
  G -->|"saved"| H["publish snapshot"]
  F -->|"no"| Z["task ends"]
  G -->|"None"| Z
```

### Duration job

`crates/realtime/src/resolve/duration.rs`:

- `duration_job_for` is pure and returns `None` unless the item is `ready`,
  has no known duration (`durationSeconds`/`durationMs` extra), is not live,
  and its `playable_url` is a direct `http(s)` URL
  (`thumbnail::is_fetchable_playable`). Relay proxy URLs never qualify, so
  ffprobe is never pointed at this server's own proxy route.
- `probe_duration` (`crates/media/src/duration.rs`) runs the SSRF gate
  (`assert_public_http_url_resolved_with_allowlist`) **before** spawning, then
  `crates/media/src/ffprobe.rs` `probe_duration`: `ffprobe_async_config` with
  `-timeout` = `PROBE_TIMEOUT` (15 s), `-probesize` 5 MiB,
  `-analyzeduration` 5 s, a protocol whitelist, and `-http_proxy` pointing at
  the egress when one is installed.
- The reported length must be finite, positive and ≤ 24 h
  (`MAX_DURATION_SECS`) or the probe fails.
- On success the stamp goes through `room_state_update` (CAS). `stamp_duration`
  refuses when the item is gone, its `source_url` changed, or a duration
  arrived meanwhile. The caller publishes the saved snapshot.

### Thumbnail job

`crates/realtime/src/resolve/thumbnail.rs`:

- `thumbnail_job_for` requires `ready`, no `thumbnailUrl` extra, and a direct
  upstream `playable_url`. The cache key is `sha256(source_url)`.
- `run_thumbnail_job` uses the process-wide `ThumbnailCache::shared()` (disk
  directory from `THUMBNAIL_CACHE_DIR` or a temp dir). `try_acquire(key)` is a
  single-flight guard: a second job for the same key returns `None` and does
  nothing.
- `cached_path` short-circuits generation when the file exists; otherwise the
  generation runs under `GENERATION_TIMEOUT` (25 s):
  ffprobe looks for an `attached_pic` stream, and either that picture or a
  single frame at `offset_secs(duration)` is extracted with `ffmpeg`
  (`-frames:v 1`, `-timeout 10000000` µs, `-http_proxy` when installed). The
  staged file is validated for the JPEG SOI marker and renamed into the cache.
- The URL is SSRF-gated before ffmpeg runs; the same DNS-rebind window as the
  duration probe is documented in `crates/media/src/duration.rs`.
- The stamp writes `thumbnailUrl` into the item's `extra` and CAS-saves; the
  caller publishes the snapshot.

### Side effects

| Kind | Detail |
|------|--------|
| Valkey | `media:ytdlp:resolve-lease:{room}:{item}`, `media:ytdlp:pending-resolves`, yt-dlp crate cache keys under `yt-dlp:*`, room state keys |
| SQL | durable room record through the CAS path |
| Disk | thumbnail cache directory (shared, content-addressed) |
| Subprocess | `ffprobe`, `ffmpeg`, and yt-dlp (through the crate) |
| Network | every read through the in-process egress proxy |
| Fan-out | `room:snapshot` per stamped state |
| Logs | `debug` for probe/generation failures and skipped writes |

### Failure behaviour

Every failure is a no-op on the item: a failed probe or generation logs and
returns `None`, so the item keeps no duration/thumbnail and nothing is
retried until another resolve of the same item produces a new job. A CAS
failure during the stamp logs `debug` and drops the result.

## Stale upstream refresh

File: `crates/realtime/src/resolve/stale_refresh/` (`mod.rs`, `refresh.rs`),
wired in `crates/api/src/routes/proxy.rs` as `ProxyState.stale_hook =
StaleRefresh::live(...)`.

### Trigger

`crates/media/src/proxy/handler.rs` calls `on_stale_upstream(&payload)` when a
non-HEAD proxied fetch answers 401, 403, 404 or 410, then answers the client
409 `upstream_expired`. The hook spawns one task and returns, so the 409 is not
delayed.

### Algorithm

```mermaid
flowchart TD
  A["on_stale_upstream"] --> B{"payload has roomId + mediaId?"}
  B -->|"no"| Z["debug log, nothing"]
  B -->|"yes"| C{"within 60s cooldown?"}
  C -->|"yes"| Z
  C -->|"no, record now"| D["spawn refresh task"]
  D --> E["load room"]
  E --> F["find item, read source_url"]
  F --> G["resolve source UNCACHED (valkey_url=None)"]
  G --> H["reload room"]
  H --> I["mint every URL of the fresh resolve"]
  I --> J["apply_resolved under CAS"]
  J --> K["put_state, publish refreshed snapshot"]
```

- Cooldown map: `HashMap<(room, item), last_ms>` behind a `Mutex`, bounded by
  `STALE_REFRESH_TRACKED_MAX` (1024). At the cap it drops entries older than
  the cooldown, and if still full it removes one arbitrary key.
- The re-resolve uses `run_resolver_uncached`, which clears `valkey_url` so the
  yt-dlp video cache cannot return the same expired URLs.
- The room is re-loaded after the (slow) resolve; the commit refuses when the
  item is gone or its `source_url` changed while the resolve ran.
- Every step logs and returns without writing when it fails: room gone, load
  error, empty source URL, resolve error, mint error, apply refusal, save
  error.

### Messages it sends

`room:snapshot` through the fan-out on success. Nothing on failure.

### How it stops

The task ends when `refresh` returns. There is no cancellation path, no
shutdown check, and no join: a refresh in flight during drain finishes or is
cut by runtime shutdown.

### Failure behaviour

Retry is implicit and per client request: the next stale response for the same
item after the cooldown starts another refresh. A permanently broken source
therefore costs at most one resolve per minute per item.

## Caption enrichment

File: `crates/media/src/resolve/enrich.rs` `spawn_caption_enrichment`.

A `tokio::spawn` that runs one extra extract when enrichment is enabled and the
URL is a native provider, then calls the caller's `apply` closure with the text
tracks. Failures and disabled cases skip `apply`.

**No production caller.** `REALTIME__YOUTUBE_CAPTION_ENRICH` exists in
`RealtimeArgs`, but neither `src/` nor `crates/` calls
`spawn_caption_enrichment`, so no such task is ever created in the current
build.

## Nested work inside a resolve

Not workers, but they bound every resolve and appear in the failure paths
above:

| Seam | File | Effect |
|------|------|--------|
| yt-dlp slot gate | `crates/media/src/ytdlp/gate.rs` `with_slot` | one `Semaphore` permit (`YTDLP_MAX_CONCURRENT`), whole future bounded by `YTDLP_TIMEOUT_MS` |
| yt-dlp negative cache | `crates/media/src/ytdlp/neg_cache.rs` | 60 s `media:ytdlp:neg:{hash}`; also has no production caller |
| extract lock | `crates/media/src/ytdlp/lock.rs` | cluster-wide single flight for one URL hash with a 150 ms poll; no production caller |
| resolve lease with heartbeat | `crates/media/src/ytdlp/lease.rs` | TTL renewal guard; no production caller (the live path uses `try_acquire` directly) |
