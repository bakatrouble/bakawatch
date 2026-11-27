# Workers seen

Spawned loops, sweeps, queues and off-thread work in `crates/realtime/src`.
File and function only; a later agent writes the full worker docs.

| # | Worker | File | Function |
| --- | --- | --- | --- |
| 1 | Paced resolve queue worker (single task, arrival order, start-to-start delay) | `crates/realtime/src/resolve/queue.rs` | `ResolveQueue::spawn` |
| 2 | Resolve queue construction and restart | `crates/realtime/src/hub/mod.rs` | `spawn_resolve_queue`, `RoomHub::with_serve_config` |
| 3 | Per-room ticker (250 ms: wait, sponsor, presence, control) | `crates/realtime/src/hub/ticker.rs` | `ensure_started` |
| 4 | Per-room room-state pub/sub subscriber | `crates/realtime/src/hub/room_cache.rs` | `RoomCache::ensure_subscriber` → `live_subscriber` |
| 5 | Subscriber shutdown sleep / message drain | `crates/realtime/src/hub/room_cache.rs` | `shutdown_sleep`, `drain_messages` |
| 6 | Room cache eviction (aborts the subscriber) | `crates/realtime/src/hub/room_cache.rs` | `RoomCache::evict` |
| 7 | Background duration-then-thumbnail job | `crates/realtime/src/hub/playlist.rs` | `spawn_background_jobs` |
| 8 | Temporary-room sweep loop | `crates/realtime/src/room/lifecycle/sweep.rs` | `spawn_sweep_task_with_shutdown` |
| 9 | Single sweep pass (also run by the loop) | `crates/realtime/src/room/lifecycle/sweep.rs` | `sweep_once` |
| 10 | Stale-upstream refresh task | `crates/realtime/src/resolve/stale_refresh/refresh.rs` | `StaleRefreshHook::on_stale_upstream` → `refresh` |
| 11 | Stale-refresh cooldown prune | `crates/realtime/src/resolve/stale_refresh/mod.rs` | `StaleRefresh::in_cooldown` |
| 12 | argon2id offload (`spawn_blocking`, one call per hash/verify) | `crates/realtime/src/identity/argon.rs` | `blocking` |
| 13 | Abandoned-resolve reclaim handler (invoked by the media crate's reclaim task) | `crates/realtime/src/resolve/reclaim.rs` | `handle_abandoned_resolve`, `handle_abandoned_resolve_live` |
| 14 | Reclaim interval (the spawn itself is unconditional in `main.rs`) | `crates/realtime/src/resolve/reclaim.rs` | `reclaim_task_interval` |

Related but outside this crate:
- `bakawatch_media::ytdlp::spawn_reclaim_task` walks
  `media:ytdlp:pending-resolves` and calls #13.
- The WS transport (`bakawatch-ws`) owns the socket tasks that subscribe to the
  fan-out channel (#1 in `hub/fanout.rs` is not a task itself) and the
  `RoomHub::drain` shutdown path.
