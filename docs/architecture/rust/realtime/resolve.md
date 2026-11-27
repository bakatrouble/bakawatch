# resolve — background resolve jobs

Files:

| File | Lines |
| --- | --- |
| `crates/realtime/src/resolve/mod.rs` | 11 |
| `crates/realtime/src/resolve/queue.rs` | 57 |
| `crates/realtime/src/resolve/live.rs` | 288 |
| `crates/realtime/src/resolve/first_play.rs` | 142 |
| `crates/realtime/src/resolve/mint.rs` | 356 |
| `crates/realtime/src/resolve/duration.rs` | 183 |
| `crates/realtime/src/resolve/thumbnail.rs` | 211 |
| `crates/realtime/src/resolve/reclaim.rs` | 149 |
| `crates/realtime/src/resolve/stale_refresh/mod.rs` | 196 |
| `crates/realtime/src/resolve/stale_refresh/refresh.rs` | 233 |

Purpose: resolve queued/lazy playlist items and keep them playable: first play,
the live (socket) playlist command path, proxy-token mint, duration and
thumbnail write-back, abandoned-lease reclaim, and stale upstream refresh.

Depends on: `crates/media` (resolver, yt-dlp wrapper, proxy mint, duration
probe, thumbnail, SponsorBlock enrichment, Jellyfin), `bakawatch_egress`
(SystemDns, AllowList), `bakawatch_store` (`Store`, leases, tokens, keys),
`bakawatch_schema`, `crate::config::WsConfig`, `crate::playlist`,
`crate::room::store`.

---

## resolve/queue.rs — process-wide paced resolve queue

Every queued resolve goes through one worker, so shared external sources see at
most one resolve start per `delay`, whichever room asked. Pacing is
start-to-start: items run one at a time in arrival order; an item that already
overran the delay adds no further wait. An item arriving at an idle queue with
the delay elapsed is picked up immediately (no special path).

| Item | Signature | Behaviour |
| --- | --- | --- |
| `ResolveQueue<J>` | `struct { tx: mpsc::UnboundedSender<J> }`, `Clone, Debug` | Sender half; cheap to clone; the worker stops when the last clone drops. |
| `ResolveQueue::spawn` | `fn spawn<F, Fut>(delay: Duration, run: F) -> Self` where `F: Fn(J) -> Fut + Send + 'static`, `Fut: Future<Output = ()> + Send + 'static` | Creates an unbounded channel and spawns the worker: `recv` → `run(job).await` → sleep `delay - elapsed` when positive. Must be called inside a Tokio runtime. |
| `ResolveQueue::enqueue` | `fn enqueue(&self, job: J)` | Non-blocking send; a closed worker logs `warn!` `resolve queue worker stopped; queued resolve dropped`. |

The queue is generic; this crate uses `ResolveQueue<crate::hub::playlist::ResolveJob>`
(`hub::RoomHub::with_serve_config` restarts it when the config changes).

---

## resolve/live.rs — resolver and socket playlist entry points

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `SyncOutcome` | `enum { Done, Resolve { item_id, url, name: Option<String> } }` | Whether a resolve must run after the sync op. |
| `allowlist` | `fn allowlist(serve: &WsConfig) -> AllowList` | `AllowList::from_entries(&serve.proxy_allow_private_hosts)`; a malformed config falls back to empty (fail-closed). |
| `apply_sync_op` | `fn apply_sync_op(state: &mut RoomState, cmd: &PlaylistCommand, ctx: &PlaylistCtx<'_>, can_mutate: bool) -> Result<SyncOutcome, PlaylistCmdError>` | `Select` → `SelectLocked`. `Advance` → `playlist::advance::advance`; `Noop` → `Done`; `Advanced` returns `Resolve` when the new head `is_lazy_remote()` (imported items and add-url rows resolve on first play), else `Done`. `ItemError` → `player_writeback::item_error`. `ItemDuration` takes the first of `durationSeconds`, `durationMs`, `duration` (no unit conversion) else `BadPayload`. `ItemTitle` → `item_title`. |
| `run_resolver` | `async fn run_resolver(store: &Store, serve, allow: &AllowList, url: &str, name: Option<&str>) -> Result<ResolvedMedia, ResolveFailure>` | `resolve_with` using `serve.ytdlp` (shared cache enabled). Every yt-dlp extract runs under the URL's cluster-wide lock. |
| `run_resolver_uncached` | `async fn run_resolver_uncached(store: &Store, serve, allow, url, name) -> Result<ResolvedMedia, ResolveFailure>` | Clones the yt-dlp config with `valkey_url = None`, so the extract hits YouTube instead of the video cache. Used by stale refresh. |
| `resolve_with` (private) | `async fn resolve_with(store: &Store, ytdlp: &YtDlpConfig, serve, allow, url, name) -> Result<ResolvedMedia, ResolveFailure>` | Builds `CorsProbe` with `ReqwestTransport::with_upstream` (failure → `MetadataFailed("resolver unavailable: ...")`), builds `YtDlp`, opens the crate-cache reader when `valkey_url` is set, wraps the extractor in `LockedExtractor` (sha256 URL lock; waiters read the shared cache), calls `resolve_media_source` with `{url, name, allow, dns: SystemDns, extractor, cors, jellyfin}`, then `enrich_resolved(..., serve.sponsorblock_base_url)`. |
| `begin_playlist_live` | `async fn begin_playlist_live(backend: &RoomBackend, serve, cmd: &PlaylistCommand, room_id, actor_id: Option<&str>, now_ms, can_mutate: bool) -> Result<(RoomState, SyncOutcome), Value>` | CAS update through `RoomBackend::update_room` with `apply_sync_op`. `debug!` with redacted room and revision. `Mutate(e)` → `e.event()`, `NotFound` → `room_not_found` event, other → `internal` event. |
| `finish_playlist_resolve` | `async fn finish_playlist_resolve(store, serve, room_id, actor_id: Option<&str>, item_id) -> (Vec<ServerMessage>, Option<DurationJob>, Option<ThumbnailJob>)` | Single-flight through `first_play::resolve_item_once` with a closure calling `run_resolver`. `Applied(saved)` → `([snapshot], duration_job_for(...), thumbnail_job_for(...))`; `Skipped` → `([], None, None)`; `Failed` → `([room:error internal], None, None)`. The jobs run in the background at the caller (`hub::playlist`). |

---

## resolve/first_play.rs — resolve-once with the resolve lease

An import adds items as `resolving`. Advancing onto one (or add/retry) reports
`SyncOutcome::Resolve`; `resolve_item_once` runs the single resolve. The
single-flight guard is the N02 resolve lease
(`media:ytdlp:resolve-lease:{room}:{item}`, `store.leases.try_acquire`, atomic
`SET NX`), tracked in the reclaim set so a crash is re-queued by reclaim. The
item-state pre-filter (`resolving` + non-empty source URL) is checked twice:
in the pure op and after re-loading.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `ResolveOnce` | `enum { Applied(Box<RoomState>), Skipped, Failed }` | `Applied` carries the saved state for the snapshot; `Skipped`: missing room/item, no longer lazy, or the lease is held; `Failed`: a store step failed (`room:error internal`). |
| `FirstPlayTarget<'a>` | `struct { serve: &'a WsConfig, allow: &'a AllowList, actor_id: Option<&'a str>, room_id: &'a str, item_id: &'a str }`, `Clone, Copy` | Bundles the call site under the argument-count lint. |
| `resolve_item_once` | `async fn resolve_item_once<D, F, Fut>(store, dns: &D, target: &FirstPlayTarget<'_>, resolve: F) -> ResolveOnce` | Load room (`Skipped`/`Failed`), find the item and require `is_lazy_remote()` (`Skipped`), take the URL and name. TTL from `lock_heartbeat_ttl_secs(serve.ytdlp_timeout_ms)`, token from `fresh_lock_token`, member from `encode_pending_member(room, item)`. `try_acquire`: error → `Failed`, false → `Skipped`. `track_pending(member, ttl*2)` failure releases the lease and returns `Failed`. Runs the closure, builds `PlaylistCtx` and `MintTarget`, `prepare_outcome` (mint, before the write), then `room_state_update` applies `apply_prepared` to the record re-read under the CAS (SYNC-285), releases the lease and untracks. Success → `Applied(saved)`, else `Failed`. |

---

## resolve/mint.rs — proxy tokens for resolved items

Relay plans mint through `mint_or_reuse` (SSRF-gated, deduped by URL, sliding
TTL, room + item context); `playableUrl` becomes `/api/media/proxy/{token}` and
`sourceUrl` keeps the original. Direct plans keep their URL. YouTube timedtext
tracks and any URL carrying a server API key are minted; a failed track mint
drops that track. Paired-HLS masters mint each child URI, rewrite the body to
same-origin URLs, then mint one synthetic token for the master. A playable mint
failure marks the item `error` with the message and clears `playableUrl`.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `MintTarget<'a>` | `struct { room_id: String, item_id: String, allow: &'a AllowList, now_ms: u64 }` | Mint inputs. |
| `mint_playable_url` | `async fn mint_playable_url<D: DnsLookup>(store, dns, media: &ResolvedMedia, target) -> Result<String, String>` | Non-relay → the raw playable URL. Paired HLS → `rewrite_paired_master_body` + `mint_synthetic_playlist`; else `mint_or_reuse`. Returns `proxy_url(token)` or the mint error message. |
| `mint_caption_tracks` | `async fn mint_caption_tracks<D>(store, dns, tracks: Vec<TextTrack>, target) -> Vec<TextTrack>` | Mints tracks where `must_mint`; clears `needs_mint`; drops a track on failure (`warn!`). |
| `mint_audio_tracks` | `async fn mint_audio_tracks<D>(store, dns, tracks: Vec<AudioTrack>, target) -> Vec<AudioTrack>` | Mints tracks with an api key in the src; drops on failure. |
| `must_mint` (private) | `fn must_mint(src: &str) -> bool` | YouTube timedtext URL or `carries_api_key`. |
| `mint_track_src` (private) | `async fn -> Result<String, MintError>` | `mint_or_reuse` then `proxy_url`. |
| `mint_resolved` | `async fn mint_resolved<D>(store, dns, media: ResolvedMedia, target) -> Result<ResolvedMedia, String>` | Playable first (failure fails the whole item), then `apply_minted_playable`, then best-effort thumbnail, caption tracks, audio tracks. |
| `apply_minted_playable` (private) | `fn apply_minted_playable(media: &mut ResolvedMedia, playable: &str)` | Points the playable URL and every stream whose `src` matched the upstream URL at the minted URL. |
| `mint_thumbnail` (private) | `async fn -> Option<String>` | Best-effort; `None` on failure (`warn!`). |
| `prepare_outcome` (`resolve/prepared.rs`) | `async fn prepare_outcome<D>(store, dns, outcome: Result<ResolvedMedia, ResolveFailure>, target: &MintTarget) -> PreparedOutcome` | `Ok` → `mint_resolved` (`Resolved` or `MintFailed`); `Err` → `Failed(failure)`. Touches no room record, so it runs before a fenced write. |
| `apply_prepared` (`resolve/prepared.rs`) | `fn apply_prepared(state: &mut RoomState, item_id, prepared: &PreparedOutcome, ctx) -> Result<(), PlaylistCmdError>` | `Resolved` → `apply_resolved`; `MintFailed` clears `playable_url` and calls `apply_resolve_error(message)`; `Failed` → `apply_resolve_error(failure)`. Pure; the caller runs it inside the CAS closure. |
| `finalize_resolve` | `async fn finalize_resolve<D>(state: &mut RoomState, store, dns, outcome, ctx, target) -> Result<(), PlaylistCmdError>` | `prepare_outcome` then `apply_prepared` on an in-memory state. Persisting is the caller's. |
| `handle_abandoned_resolve_with_mint` | `async fn handle_abandoned_resolve_with_mint<D, F, Fut>(store, dns, serve, target: MintTarget<'_>, resolve: F) -> ReclaimDecision` | Reclaim wrapper: resolves, mints, then `reclaim::handle_abandoned_resolve`; a mint failure becomes `ResolveFailure::MetadataFailed("proxy mint failed: ...")`, so the item is marked error and no raw URL lands. |

---

## resolve/duration.rs — ffprobe duration write-back

`duration_job_for` decides purely: item `ready`, no known duration
(`durationSeconds`/`durationMs`), not live, and the playable URL is a direct
upstream `http(s)` URL (never a same-origin proxy path). `run_duration_job`
performs one bounded probe and persists through `player_writeback::item_duration`
via the CAS write, so the result fans out as a normal snapshot. Any failure is
a no-op.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `DurationJob` | `struct { room_id, item_id, source_url, fetch_url }` | One pending probe; `source_url` is the staleness check, `fetch_url` what ffprobe reads. |
| `known_duration_secs` | `fn known_duration_secs(&PlaylistItem) -> Option<f64>` | `item_duration_ms / 1000`. |
| `duration_job_for` | `fn duration_job_for(&RoomState, room_id, item_id) -> Option<DurationJob>` | The decision above. |
| `DurationSkip` | `pub enum { Skipped }` | Mutation refusal. |
| `run_duration_job` | `async fn run_duration_job(store, serve, job) -> Option<RoomState>` | `probe_secs`, then `room_state_update` with `stamp_duration`; `Some(saved)` or `None` with a `debug!`. |
| `probe_secs` (private) | `async fn -> Option<f64>` | `probe_duration(fetch_url, allow, SystemDns)`; failure logs `debug!` with redacted room and leaves the item. |
| `stamp_duration` | `pub fn stamp_duration(state, item_id, expected_source, secs, ctx) -> Result<(), DurationSkip>`; the duration tests call it directly | Refuses when the item is gone, its `source_url` changed, or a duration landed; otherwise `item_duration`. |

---

## resolve/thumbnail.rs — ffmpeg thumbnail write-back

`thumbnail_job_for` decides purely: `ready`, no `thumbnailUrl`, playable URL is
a direct upstream `http(s)` URL. `run_thumbnail_job` generates into the shared
thumbnail cache (single-flight per key) and persists through the CAS write.
Failure is a no-op.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `THUMBNAIL_URL_EXTRA` | `pub const &str = "thumbnailUrl"` | Extra key; surfaces flattened in the snapshot. |
| `ThumbnailJob` | `struct { room_id, item_id, source_url, key, fetch_url, duration_secs: Option<f64> }` | `key = sha256(source_url)`; duration is the frame offset. |
| `item_thumbnail_url` | `fn item_thumbnail_url(&PlaylistItem) -> Option<&str>` | The item's `thumbnail_url` field (durable). |
| `is_fetchable_playable` | `pub(crate) fn is_fetchable_playable(&str) -> bool` | Parses as a URL with scheme `http`/`https`. Shared with the duration probe. |
| `thumbnail_job_for` | `fn thumbnail_job_for(&RoomState, room_id, item_id) -> Option<ThumbnailJob>` | The decision above. |
| `apply_thumbnail_result` | `fn apply_thumbnail_result(state, item_id, key, generated: bool, now) -> bool` | `false` when not generated, item gone, not `ready`, or already stamped; otherwise writes `thumbnail_url(key)`, bumps revision. |
| `ThumbnailSkip` (private) | `enum { Skipped }` | Mutation refusal. |
| `run_thumbnail_job` | `async fn run_thumbnail_job(store, serve, job) -> Option<RoomState>` | `ThumbnailCache::shared()`, `path_for_key` (`None` when the cache dir is unavailable), `try_acquire(key)` (`None` when generating elsewhere), generate when not cached, then `room_state_update` + `stamp_thumbnail`. |
| `generate_into_cache` (private) | `async fn -> bool` | `generate_thumbnail(fetch_url, duration_secs, dest, allow, SystemDns)`; logs `debug!` on success/failure. |
| `log_generated`, `log_generation_failed` (private) | logging | Redacted room, item id, source/error at `debug`. |
| `stamp_thumbnail` (private) | `fn -> Result<(), ThumbnailSkip>` | Refuses when the item is gone or `source_url` changed; then `apply_thumbnail_result`. |

---

## resolve/reclaim.rs — abandoned resolve leases

The reclaim pass itself lives in `crates/media` (`spawn_reclaim_task`) and hands
each abandoned `(room, item)` here. An item still `resolving` is re-run through
the resolver plus mint; anything else is dropped. A failed re-run marks the item
error with `RESOLVE_ABANDONED` (`resolve_abandoned`).

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `should_spawn_reclaim` | `fn should_spawn_reclaim(has_live_store: bool) -> bool` | Identity; `main.rs` gates the spawn to the live Valkey backend. |
| `reclaim_task_interval` | `fn reclaim_task_interval(serve: &WsConfig) -> Duration` | `reclaim_interval_ms(serve.ytdlp_timeout_ms)` — `max(5 s, lock_ttl × 500 ms)`. |
| `PendingResolve` (private) | `struct { state, url, name }` | The selected item plus its room state. |
| `load_pending_resolve` (private) | `async fn -> Result<Option<PendingResolve>, ()>` | Loads the room; absent → `Ok(None)`; load error → `Err(())` with `warn!`; item absent or not `resolving` → `Ok(None)`. |
| `handle_abandoned_resolve` | `async fn handle_abandoned_resolve<F, Fut>(store, serve, room_id: String, item_id: String, resolve: F) -> ReclaimDecision` | Load the pending item (no snapshot kept); resolve; then `room_state_update` on the record re-read under the CAS: `apply_resolved` → `Requeued`, or `MarkedError` on a reducer refusal; resolve failure → `apply_resolve_error(RESOLVE_ABANDONED)` + `MarkedError`. A failed write logs `warn!` and returns `MarkedError`. |
| `handle_abandoned_resolve_live` | `async fn handle_abandoned_resolve_live(store, serve, room_id, item_id) -> ReclaimDecision` | Live wiring: builds `MintTarget`, calls `mint::handle_abandoned_resolve_with_mint` with `run_resolver`. |

---

## resolve/stale_refresh — re-resolve expired upstream URLs

YouTube-style signed URLs expire; the media proxy answers `409
upstream_expired` and fires the `StaleRefreshHook`. This module is the real hook:
on a stale response for a payload with `room_id` and `media_id` it re-resolves
the item's `source_url` uncached, mints the whole result, applies it, and fans
out `room:snapshot`. The first 409 stands. Cooldown: one refresh per
`(room, item)` per `STALE_REFRESH_COOLDOWN_MS` (60 s), tracked in a bounded
in-process map; a payload without room/item ids never refreshes. The refresh
always runs in a spawned task.

### mod.rs

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `STALE_REFRESH_COOLDOWN_MS` | `pub const u64 = 60_000` | Per-item cooldown. |
| `STALE_REFRESH_TRACKED_MAX` | `pub const usize = 1024` | Cooldown map bound; pruned to recent entries, then one oldest entry evicted. |
| `StaleClock` | `trait { fn now_ms(&self) -> u64 }`, `Clone + Send + Sync + Debug` | Injectable clock. |
| `SystemStaleClock` | `struct` (`Default`) | Production clock via `room::state::now_ms`. |
| `StaleResolve` | `trait { fn resolve(&self, url: String, name: Option<String>) -> impl Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send }`, `Clone + Send + Sync + Debug` | Injectable resolver. |
| `LiveStaleResolve` | `struct { serve: WsConfig, allow: AllowList, store: Store }` | Production resolver: `run_resolver_uncached` (boxed) under the URL lock, without cache hits. |
| `StaleRefreshTarget<D, V, C>` | `struct { store, dns, fanout, allow, youtube_iframe_default, playlist_limit, action_log_limit, clock, resolve }` | Constructor wiring, kept under the argument-count lint. |
| `StaleRefresh<D, V, C>` | `struct { target, last_refresh_ms: Arc<Mutex<HashMap<(String, String), u64>>> }` | The hook. |
| `StaleRefresh::new` | `fn new(target) -> Self` | Build. |
| `in_cooldown` (private) | `fn in_cooldown(&self, room_id, item_id, now: u64) -> bool` | Locked map: true when the last refresh is younger than the cooldown (`debug!`); otherwise prunes to recent entries past the bound, evicts one entry if still full, records `now`, returns false. |
| `StaleRefresh::live` | `fn live(store: &Store, fanout: &Fanout, serve: &WsConfig) -> StaleRefresh<SystemDns, LiveStaleResolve, SystemStaleClock>` | Production wiring. |

### refresh.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `impl StaleRefreshHook for StaleRefresh` | `async fn on_stale_upstream(&self, payload: &ProxyPayload)` | Requires both ids (`debug!` otherwise); cooldown check; clones `self` and `tokio::spawn`s `refresh(room, item)` so the 409 returns immediately. |
| `refresh` (private) | `async fn refresh(&self, room_id: String, item_id: String)` | `load_room` → `source_target` (requires a non-blank source URL) → `resolve_source` → `mint_media` → `commit` (fenced write on the record re-read at write time: source URL unchanged, `apply_resolved`) → `info!` and publish the stored `room:snapshot`. Any failure returns silently after its own log line. |
| `load_room` (private) | `async fn -> Option<RoomState>` | `get_state`; absent → `debug!`, error → `warn!`. |
| `resolve_source` (private) | `async fn -> Option<ResolvedMedia>` | Injected resolver; failure `warn!`. |
| `mint_media` (private) | `async fn -> Option<ResolvedMedia>` | `mint_resolved`; failure `warn!`. |
| `commit` (private) | `async fn -> Option<RoomState>` | `room_state_update` with a `CommitRefusal` (`Gone`, `SourceChanged`, `Apply`): item must exist and keep the same `source_url`; `apply_resolved` with `PlaylistCtx {actor_id: None, ...}`. Returns the stored room. |
| `SourceTarget` (private) | `struct { url, name }` | |
| `source_target` (private) | `fn -> Option<SourceTarget>` | Item and non-blank source URL. |
| `room_gone`, `load_failed`, `item_event`, `apply_failed`, `save_failed` (private) | logging | `debug!`/`warn!` with room and item ids (not redacted here). |

Sequence:

```mermaid
sequenceDiagram
  participant Proxy as media proxy
  participant Hook as StaleRefresh
  participant Worker as spawned refresh
  participant Store
  participant Fanout
  Proxy->>Hook: on_stale_upstream(payload)
  Hook->>Hook: cooldown check
  Hook-->>Proxy: return (409 stands)
  Hook->>Worker: spawn refresh(room, item)
  Worker->>Store: get_state
  Worker->>Worker: pick source_url
  Worker->>Worker: run_resolver_uncached
  Worker->>Store: get_state again
  Worker->>Worker: mint_resolved
  Worker->>Store: room_state_update (CAS)
  Worker->>Fanout: room:snapshot
```

---

## Resolve queue and lease state machine

```mermaid
stateDiagram-v2
  [*] --> Lazy: import / add leaves item resolving
  Lazy --> Queued: enqueue (import remaining) or advance onto it
  Queued --> Running: worker picks the job
  Running --> Leased: try_acquire SET NX ok
  Running --> Skipped: lease held or item no longer lazy
  Leased --> Ready: prepare_outcome and apply_prepared ok, CAS write applied
  Leased --> Error: resolve or mint failure
  Leased --> LeaseLost: crash before release
  LeaseLost --> Queued: reclaim pass hands it back
  Ready --> [*]
  Error --> Lazy: retry_reset
  Skipped --> [*]
```

Notes:
- The lease TTL is `lock_heartbeat_ttl_secs(ytdlp_timeout_ms)` (`ceil(ms/2000)+5`,
  clamped 10–30 s); the pending member is tracked with twice that TTL.
- `resolve_item_once` releases the lease and untracks in all cases after the
  resolve. Only a crash leaves it for reclaim.
- The reclaim interval is `max(5 s, lock_ttl × 500 ms)`.
- The queue paces *starts*; a job's own resolve time is not bounded by the
  queue (the resolver enforces `ytdlp_timeout_ms`).
