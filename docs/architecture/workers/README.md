# Background workers

Everything in bakawatch that runs without a direct request: spawned tasks,
timer loops, channel consumers, pub/sub subscribers, and client-side timers.
Each worker is described where it is started, what wakes it, what it does,
what it writes, how it ends, and what happens when it fails.

Scope: `src/`, `crates/*/src/`, `web/src/`. Tests are out of scope (a test
file is cited only when it pins behaviour).

## What counts as a worker here

- A task created with `tokio::spawn` that outlives the call that created it.
- A loop driven by `tokio::time::interval`, `sleep`, or a `select!` arm.
- A consumer of a channel (`mpsc`, `broadcast`, `watch`) or of a Valkey
  `SUBSCRIBE` stream.
- A client-side `setInterval` / `setTimeout` / watcher that acts on its own.

Not counted: request-scoped async handlers, retry loops inside one call (for
example the room-state CAS loop in `crates/realtime/src/room/store.rs`), and
one-shot `spawn_blocking` calls for hashing.

## The workers

| # | Worker | Started from | Lifetime | Trigger | Ends when | Doc |
|---|--------|--------------|----------|---------|-----------|-----|
| 1 | Resolve queue worker | `crates/realtime/src/hub/mod.rs` `spawn_resolve_queue` → `crates/realtime/src/resolve/queue.rs` `ResolveQueue::spawn` | process (restarted by `with_serve_config`) | `mpsc::UnboundedSender` enqueue | last sender dropped (hub dropped) | [03](03-resolve-workers.md#resolve-queue-worker) |
| 2 | Resolve job body | runs inside worker 1 (`hub/playlist.rs` `run_resolve_job`) | one job | dequeued job | job returns | [03](03-resolve-workers.md#resolve-job-body) |
| 3 | Duration + thumbnail job | `crates/realtime/src/hub/playlist.rs` `spawn_background_jobs` | one task per resolve that needs either | return of the resolve job | probes finish | [03](03-resolve-workers.md#duration-and-thumbnail-background-jobs) |
| 4 | Stale-upstream refresh | `crates/realtime/src/resolve/stale_refresh/refresh.rs` `on_stale_upstream` | one task per accepted stale response | proxy upstream 401/403/404/410 | refresh returns | [03](03-resolve-workers.md#stale-upstream-refresh) |
| 5 | Caption enrichment | `crates/media/src/resolve/enrich.rs` `spawn_caption_enrichment` | one task | caller (none in production) | extract returns | [03](03-resolve-workers.md#caption-enrichment) |
| 6 | yt-dlp reclaim pass | `src/main.rs` `spawn_resolve_reclaim` → `crates/media/src/ytdlp/reclaim.rs` | process | timer, first pass immediately | shutdown watch | [04](04-reclaim-and-sweep.md#resolve-lease-reclaim) |
| 7 | Temporary-room sweep | `src/main.rs` `spawn_room_sweep` → `crates/realtime/src/room/lifecycle/sweep.rs` | process | timer, first pass immediately | shutdown watch | [04](04-reclaim-and-sweep.md#temporary-room-sweep) |
| 8 | Room ticker | `crates/ws/src/inbound/join.rs` `announce_join` → `crates/realtime/src/hub/ticker.rs` `ensure_started` | per room | 250 ms interval | room empty or drain | [02](02-room-runtime.md#room-ticker) |
| 9 | Room-state subscriber | `crates/realtime/src/hub/ticker.rs` via `RoomCache::ensure_subscriber` | per room | Valkey pub/sub message | shutdown, eviction, or abort | [02](02-room-runtime.md#room-state-subscriber) |
| 10 | Egress accept loop | `crates/egress/src/proxy/mod.rs` `Proxy::start` | process | TCP accept | `Proxy` dropped | [01](01-process-lifecycle-and-egress.md#egress-proxy) |
| 11 | Egress connection task | `crates/egress/src/proxy/server.rs` `accept_loop` | per connection | accepted socket | connection closed | [01](01-process-lifecycle-and-egress.md#per-connection-tasks) |
| 12 | Egress tunnel relay | `crates/egress/src/proxy/server.rs` `spawn_relay` | per CONNECT | HTTP upgrade completes | either side closes | [01](01-process-lifecycle-and-egress.md#per-connection-tasks) |
| 13 | Egress upstream/origin driver | `crates/egress/src/proxy/upstream.rs`, `forward.rs` | per chained request | new hyper client connection | connection ends | [01](01-process-lifecycle-and-egress.md#per-connection-tasks) |
| 14 | Telemetry batch exporters | `crates/telemetry/src/init.rs` `init` | process | library batch timers | `TelemetryGuard` dropped | [01](01-process-lifecycle-and-egress.md#telemetry-batch-exporters) |
| 15 | Socket forwarder | `crates/ws/src/transport/socket.rs` `handle_socket` | per socket | frames, tick, fan-out, drain | close decided | [05](05-socket-transport.md#socket-forwarder) |
| 16 | Socket writer | `crates/ws/src/transport/socket.rs` `spawn_writer` | per socket | outbound `mpsc` | queue closed | [05](05-socket-transport.md#socket-writer) |
| 17 | Socket heartbeat | ticker inside worker 15 (`transport/frame.rs`) | per socket | 20 s ping interval | socket closes | [05](05-socket-transport.md#heartbeat-and-clock) |
| 18 | Client reconnect loop | `web/src/realtime/ws.ts` `RoomSocket` | per page | socket close | `close()` or rejected join | [06](06-web-client.md#reconnect-backoff) |
| 19 | Client clock sync | `web/src/player/server-clock.ts`, fed by `session:clock` handlers | per page | `session:clock` frame | page unload | [06](06-web-client.md#clock-sync) |
| 20 | Presence reporter | `web/src/composables/usePresenceReporter.ts` | per room page | 500 ms poll | unmount | [06](06-web-client.md#presence-reporter) |
| 21 | Shared-pointer sender | `web/src/composables/useCursorPointer.ts` | per room page | pointer moves, 1 s heartbeat | release / unmount | [06](06-web-client.md#shared-pointer-sender) |
| 22 | Remote-pointer fade ticker | `web/src/stores/room-pointers.ts` | while pointers alive | 250 ms interval | last pointer faded | [06](06-web-client.md#remote-pointer-ticker) |
| 23 | Ambient-light sampler | `web/src/components/room/RoomStage.vue` | while enabled | 200 ms interval | setting off / unmount | [06](06-web-client.md#ambient-light-sampler) |
| 24 | YouTube iframe poll | `web/src/components/player/YoutubeIframePlayer.vue` | per iframe player | 500 ms interval | unmount | [06](06-web-client.md#youtube-iframe-poll) |
| 25 | Display ticks (control page, presence list) | `web/src/pages/Control.vue`, `web/src/components/room/RoomPresence.vue` | per page | 500 ms / 1 s | unmount | [06](06-web-client.md#display-ticks) |
| 26 | Seek-preview timers | `web/src/composables/useSeekPreview.ts`, `web/src/stores/room-seek-preview.ts` | per scrub | 200 ms throttle, 250 ms debounce, 5 s display | release / timeout | [06](06-web-client.md#seek-preview-timers) |
| 27 | Local-share responder | `web/src/composables/useLocalShare.ts` | per room page | `local-media:read` frame | unmount | [06](06-web-client.md#local-share-responder) |
| 28 | Preference persistence | `web/src/stores/device-prefs.ts`, `web/src/player/subtitle-style.ts` | per page | value change | page unload | [06](06-web-client.md#preference-persistence) |
| 29 | Local metadata probe | `web/src/composables/localMediaFiles.ts` `probeLocalMedia` | per file | file picked | metadata or 15 s | [06](06-web-client.md#local-metadata-probe) |
| 30 | UI-only timers | skin feedback, volume popover, copied flag, connection toast | per component | user action | timeout / unmount | [06](06-web-client.md#ui-only-timers) |

## Who feeds whom

```mermaid
flowchart LR
  subgraph start["Process start (main.rs)"]
    SWEEP["room sweep task"]
    RECLAIM["resolve reclaim task"]
    EGRESS["egress accept loop"]
    TEL["OTel batch exporters"]
  end

  subgraph rooms["Per room"]
    TICKER["room ticker 250ms"]
    SUB["room-state subscriber"]
  end

  subgraph sockets["Per socket"]
    FWD["forwarder select loop"]
    WR["writer task"]
    HB["ping ticker"]
  end

  subgraph resolve["Resolve path"]
    Q["resolve queue worker"]
    JOB["resolve job body"]
    MEDIA["duration + thumbnail job"]
    STALE["stale refresh task"]
  end

  TICKER -->|"presence:batch, room:control"| FANOUT(("broadcast fan-out"))
  SUB -->|"cache update"| TICKER
  CAS["room state CAS write"] -->|"publish room:id:state"| SUB
  TICKER -->|"wait/skip CAS write"| CAS

  Q --> JOB
  JOB -->|"room:snapshot / room:error"| FANOUT
  JOB --> MEDIA
  MEDIA -->|"stamped snapshot"| FANOUT
  STALE -->|"refreshed snapshot"| FANOUT
  STALE -->|"re-resolve"| EGRESS

  FANOUT --> FWD
  HB -->|"session:clock"| FWD
  FWD --> WR
  WR --> CLIENT(("client socket"))

  SWEEP -->|"delete room data"| STORE(("Valkey + SQL"))
  RECLAIM -->|"re-queue or mark error"| STORE
  TICKER --> STORE
  SUB -->|"SUBSCRIBE + GET"| STORE
```

Client side:

```mermaid
flowchart LR
  SOCK["RoomSocket reconnect loop"] -->|"re-join on open"| SRV(("server socket"))
  SRV -->|"session:clock"| CLOCK["clock blend"]
  CLOCK --> APPLY["applyToPlayer drift check"]
  SRV -->|"presence:batch / room:control"| UI["room store"]
  PRES["presence reporter 500ms"] -->|"participant:update"| SRV
  CUR["pointer sender throttle + heartbeat"] -->|"cursor:point"| SRV
  SHARE["local-share responder"] -->|"local-media:chunk"| SRV
  SRV -->|"local-media:read"| SHARE
  UI --> PTICK["remote pointer 250ms"]
  UI --> AMB["ambient sampler 200ms"]
  PREF["device prefs / subtitle style"] --> LS(("localStorage"))
```

## Facts that apply to most workers

- **Shutdown is a `watch` channel, not a task tree.** `RoomHub` owns
  `shutdown_tx: watch::Sender<bool>` (`crates/realtime/src/hub/mod.rs`);
  `hub.drain()` sends `true`. Workers get a `Receiver` from
  `hub.shutdown_watcher()`. `src/main.rs` calls `hub.drain()` inside the
  graceful-shutdown future, after the shutdown signal
  (`src/shutdown.rs` waits for SIGTERM or Ctrl-C).
- **Not every worker observes the drain signal.** Only the two binary-spawned
  loops (reclaim, sweep), the room ticker, the room-state subscriber, and the
  socket forwarder watch it. The egress accept loop is aborted when the `Proxy`
  handle drops, the resolve queue worker ends when the hub drops, the per-job
  tasks (resolve job, duration/thumbnail, stale refresh) have no shutdown
  check at all, and the telemetry exporters stop in their guard's `Drop`. All
  of them end with the process.
- **No worker in this list records a metric.** The ticker, the sweep, and the
  reclaim pass log counts; none increments a counter or histogram. yt-dlp's
  `YtDlpMetrics` counters are written by the extract hook on the resolve path
  and read by `/api/health`, not by any of these loops.
- **The fan-out channel is lossy by design.** `Fanout::publish`
  (`crates/realtime/src/hub/fanout.rs`) never blocks; with no receivers the
  event is dropped, and a lagging socket receives `RecvError::Lagged` which
  `frame.rs` ignores.

## Workers that exist but have no production caller

| Item | File | Note |
|------|------|------|
| `spawn_caption_enrichment` | `crates/media/src/resolve/enrich.rs` | exported, no caller in `src/` or `crates/` |
| `spawn_reclaim_task` (no shutdown variant) | `crates/media/src/ytdlp/reclaim.rs` | the binary uses `spawn_reclaim_task_with_shutdown` |
| `ResolveLease`, `HeartbeatGuard`, `with_extract_lock` | `crates/media/src/ytdlp/{lease,heartbeat,lock}.rs` | exported; the live resolve path takes the lease with `try_acquire` directly and starts no heartbeat (`crates/realtime/src/resolve/first_play.rs`) |

## Library-owned background work

These have no source in this repository; only their construction and
shutdown calls are in-tree.

| Library | Where configured | Note |
|---------|------------------|------|
| `opentelemetry_sdk` batch span/log processors | `crates/telemetry/src/init.rs` `.with_batch_exporter(...)` | export cadence is the library default; `TelemetryGuard::drop` calls `shutdown()` |
| Browser OTel `BatchSpanProcessor` / `BatchLogRecordProcessor` | `web/src/telemetry/browser.ts` | same; no flush on unload |
| `@pinia/colada` | `web/src/main.ts` `app.use(PiniaColada)` with no options | comment states 5 s staleTime and refetch on mount/focus/reconnect |
| SQL pool maintenance | `crates/store/src/sql/` | the pool type is created there; any idle-reaper behaviour is internal to the library |

## Related docs

- `docs/architecture/rust/realtime/hub.md` — hub state and fan-out shape
- `docs/buffering-wait.md` — the wait rules the ticker evaluates
- `docs/telemetry.md` — exporters and spans
- `docs/data-model.md` — keys and tables the workers write
