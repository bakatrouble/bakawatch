# hub — shared engine state for socket tasks

Files:

| File | Lines |
| --- | --- |
| `crates/realtime/src/hub/mod.rs` | 212 |
| `crates/realtime/src/hub/backend.rs` | 94 |
| `crates/realtime/src/hub/changes.rs` | 20 |
| `crates/realtime/src/hub/departure.rs` | 37 |
| `crates/realtime/src/hub/fanout.rs` | 58 |
| `crates/realtime/src/hub/rooms.rs` | 132 |
| `crates/realtime/src/hub/room_cache.rs` | 194 |
| `crates/realtime/src/hub/ticker.rs` | 116 |
| `crates/realtime/src/hub/playlist.rs` | 149 |
| `crates/realtime/src/hub/preview.rs` | 98 |
| `crates/realtime/src/hub/local_media.rs` | 198 |
| `crates/realtime/src/hub/abr.rs` | 118 |

`RoomHub` owns the fan-out channel, the room backend, the socket registry, the
room-state cache, the dispatch router, local-file provider state, the resolve
queue, and the shutdown flag. `bakawatch-ws` wraps it and adds per-socket config
and the drain flag.

Depends on: `bakawatch_media::local::relay::{PendingChunks, ProviderTable}`,
`bakawatch_schema::shared::{FanoutEvent, ...}`, `bakawatch_store::Store`,
`bakawatch_egress` (Dns, AllowList), `bakawatch_media` (yt-dlp, Jellyfin,
viewer capability, HLS/ABR, local relay), `crate::config`, `crate::dispatch`,
`crate::playlist`, `crate::resolve`, `crate::room`.

---

## hub/mod.rs

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `default_serve_config` (private) | `fn default_serve_config() -> WsConfig` | `WsConfig::test_config()`; production overrides via `with_serve_config`. |
| `spawn_resolve_queue` (private) | `fn spawn_resolve_queue(serve: &WsConfig) -> ResolveQueue<ResolveJob>` | `ResolveQueue::spawn(Duration::from_millis(serve.resolve_queue_delay_ms), run_resolve_job)`. Spawns a task. |
| `RoomHub` | `struct { fanout: Fanout, backend: RoomBackend, serve: WsConfig, registry: RoomRegistry, room_cache: RoomCache, router: Arc<DispatchRouter>, pending: PendingChunks, providers: ProviderTable, resolve_queue: ResolveQueue<ResolveJob>, shutdown_tx: watch::Sender<bool> }`, `Clone, Debug` | Cloned into every socket task. |
| `RoomHub::new` | `fn new(store: Store) -> Self` | Backend, test config, fan-out capacity 1024, starts the resolve worker (needs a Tokio runtime), empty registry/cache/router/pending/providers, shutdown channel `false`. |
| `with_fanout_capacity` | `fn with_fanout_capacity(mut self, capacity: usize) -> Self` | Replacement fan-out channel (queue-cap flood test). |
| `with_serve_config` | `fn with_serve_config(mut self, serve: WsConfig) -> Self` | Stores the config and restarts the resolve worker so the configured delay applies; the old worker stops when its queue handle drops. |
| `resolve_queue` | `fn resolve_queue(&self) -> &ResolveQueue<ResolveJob>` | |
| `fanout`, `backend`, `serve_config`, `registry`, `room_cache`, `router`, `pending_chunks`, `providers`, `store` | accessors | `store()` delegates to `backend.store()`. |
| `subscribe` | `fn subscribe(&self) -> broadcast::Receiver<FanoutEvent>` | S2C subscription. |
| `receiver_count` | `fn receiver_count(&self) -> usize` | Test synchronization. |
| `shutdown_watcher` | `fn shutdown_watcher(&self) -> watch::Receiver<bool>` | Shared drain signal. |
| `drain` | `fn drain(&self)` | Sends `true`: every socket closes with a close frame, new upgrades get 503 (transport side). |
| `is_draining` | `fn is_draining(&self) -> bool` | Reads the flag. |
| `note_rooms_quiet` | `async fn note_rooms_quiet(&self, sock_rooms: &HashSet<String>)` | Leave path: for each room the disconnecting socket had joined, when `registry.is_empty(room)`, stamps `empty_since_ms` through `backend.note_room_quiet`. |

`hub/changes.rs`:

| Item | Signature | Behaviour |
| --- | --- | --- |
| `publish_room_changed` | `fn publish_room_changed(hub: &RoomHub, room: &str, state: &RoomState)` | Publishes `room:snapshot` (with the effective YouTube IFrame default) and `room:admission:changed` to the room. Used by kick, role change, settings. |

`hub/departure.rs`:

| Item | Signature | Behaviour |
| --- | --- | --- |
| `RoomHub::note_participants_left` | `async fn(&self, departed: &[Departure])` | For each `(room, user)`: CAS update removing the participant row (`Infallible` mutation); when a row was removed, publishes a fresh `presence:batch` immediately (no wait for the ticker). Rooms that are gone or no longer hold the row are skipped. |

---

## hub/fanout.rs

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `FANOUT_CAPACITY` | `pub const usize = 1024` | Default channel capacity. |
| `Fanout` | `struct { tx: broadcast::Sender<FanoutEvent> }`, `Clone, Debug` | In-process broadcast wrapper; Valkey pub/sub is explicitly not used for S2C. |
| `new` | `fn new(capacity: usize) -> Self` | `capacity.max(1)`. |
| `publish` | `fn publish(&self, event: FanoutEvent) -> usize` | Fire-and-forget; returns the receiver count, `0` when there are none. |
| `sender` | `fn sender(&self) -> broadcast::Sender<FanoutEvent>` | For publish-only code (local-file serve). |
| `subscribe` | `fn subscribe(&self) -> broadcast::Receiver<FanoutEvent>` | |
| `receiver_count` | `fn receiver_count(&self) -> usize` | |

---

## hub/backend.rs

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `RoomBackend` | `struct { store: Store }`, `Clone, Debug` | Where joins and room state read/write. Failures fail closed; no in-memory stand-in. |
| `RoomLoadError` | `enum { Store(#[from] RoomStoreError) }` | Transparent. |
| `RoomBackend::new`, `store` | | |
| `handle_join` | `async fn handle_join(&self, payload: &Value, account: Option<Caller>, config: &WsConfig, now_ms: i64) -> Vec<Value>` | Delegates to `dispatch::store_join::handle_join_live`; a fresh claim also registers the room in the SQL registry. |
| `load` | `async fn load(&self, room_id: &str) -> Option<RoomState>` | `get_state(...).ok().flatten()`; store errors read as absent (the ticker skips the tick). |
| `note_room_quiet` | `async fn note_room_quiet(&self, room_id: &str, now_ms: i64)` | CAS write setting `empty_since_ms`; best-effort (a deleted room simply misses). |
| `load_room` | `async fn load_room(&self, room_id) -> Result<Option<RoomState>, RoomLoadError>` | Distinct absent (`None`) vs failure. |
| `update_room` | `async fn update_room<T, E>(&self, room_id, mutate) -> Result<(RoomState, T), RoomStateUpdateError<E>>` | `room_state_update`. |

---

## hub/rooms.rs — socket membership registry

In-process membership: `room id → (socket id → optional user id)`, plus the
per-room ticker claim set. Every socket filters fan-out events by its own joined
rooms; this registry is the membership side.

Types: `SocketId = u64`, private `Members = HashMap<SocketId, Option<String>>`,
`Departure = (String, String)` (room, user).

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `RoomRegistry` | `struct { inner: Arc<RwLock<HashMap<String, Members>>>, tickers: Arc<Mutex<HashSet<String>>>, next_id: Arc<AtomicU64> }`, `Clone, Debug, Default` | |
| `alloc_socket` | `fn alloc_socket(&self) -> SocketId` | `fetch_add(1, Relaxed)`. |
| `join` | `async fn join(&self, room, socket, user_id: Option<&str>)` | Insert; takes the write lock. |
| `leave_all` | `async fn leave_all(&self, socket) -> Vec<Departure>` | Removes the socket from every room; returns rooms where the user has no other socket left; drops empty room entries. |
| `is_empty` | `async fn is_empty(&self, room) -> bool` | True when absent or empty. |
| `live_rooms` | `async fn live_rooms(&self) -> HashSet<String>` | Rooms with at least one member. |
| `member_count` | `async fn member_count(&self, room) -> usize` | Tests. |
| `leave` | `async fn leave(&self, room, socket)` | One room; drops the entry when empty. |
| `remove_room` | `async fn remove_room(&self, room)` | After deletion; later `leave_all` is a no-op. |
| `claim_ticker` | `fn claim_ticker(&self, room) -> bool` | `true` when this caller must spawn the ticker. Poison-safe lock. |
| `release_ticker` | `fn release_ticker(&self, room)` | Lets the next join spawn a fresh ticker. Called by `TickerClaim` drop. |
| `release_ticker_if_empty` | `async fn release_ticker_if_empty(&self, room) -> bool` | Releases the claim only when the room has no members, under the membership lock. `true` when released. |
| `TickerClaim` | `struct TickerClaim` (`new`, `disarm`, `Drop`) | Holds the claim for the ticker task; releases it on every exit, including a panic, unless disarmed. |

---

## hub/room_cache.rs — per-room state cache from pub/sub

One subscriber task per room (one `SUBSCRIBE` connection each, dropped on exit)
keeps the cached `RoomState` fresh, so the 250 ms ticker reads memory instead of
a Valkey read four times a second. Subscribe and reconnect each start with one
resync read; full messages update the cache, revision-only messages cost one
read, stale messages (`revision <= cached`) are ignored.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `RoomCache` | `struct { states: Arc<RwLock<HashMap<String, RoomState>>>, subs: Arc<Mutex<HashMap<String, AbortHandle>>> }`, `Clone, Debug, Default` | |
| `get` | `async fn get(&self, room_id) -> Option<RoomState>` | Clone of the cached state. |
| `insert_newer` | `async fn insert_newer(&self, state: RoomState) -> bool` | Inserts only when the revision is newer; stale loses. |
| `sub_count` | `fn sub_count(&self) -> usize` | Tests. |
| `ensure_subscriber` | `fn ensure_subscriber(&self, room_id, state: &RoomHub)` | No-op when one runs. Spawns `live_subscriber` and stores its abort handle. Stops on shutdown or eviction. |
| `evict` | `async fn evict(&self, room_id)` | Aborts the subscriber and drops the cached state. |
| `apply_payload` | `async fn apply_payload(room, cache, backend, payload: &str)` | `decode_state_message`; malformed → `warn!` and skip; inline state → `apply_inline`; revision-only → `resync_from_store`. |
| `apply_inline` (private) | `async fn apply_inline(cache, state, envelope_rev)` | Warns on an envelope/state revision mismatch, then `insert_newer`. |
| `resync_from_store` (private) | `async fn resync_from_store(room, cache, backend)` | `backend.load`, then `insert_newer`. |
| `live_subscriber` (private) | `async fn live_subscriber(room, cache, backend, shutdown: watch::Receiver<bool>)` | Loop: resync, `store.live.subscribe_room_state(room)`. Connect failure → `warn!`, sleep 1 s (or shutdown), retry. Then `drain_messages`; exit on shutdown or stream end (reconnect). |
| `drain_messages` (private) | `async fn -> bool` | `select!` on shutdown and the stream; `true` = shutdown, `false` = stream ended. |
| `shutdown_sleep` (private) | `async fn -> bool` | 1 s sleep or shutdown. |

---

## hub/ticker.rs — per-room ticker

Started lazily by the first join, stopped when the room goes quiet or the
server drains. The 250 ms interval drives emissions only — no Valkey reads; the
room cache serves the state. `presence:batch` uses
`dispatch::should_emit_presence_batch`; `room:control` fires when the cached
`structural_revision` moves past the baseline taken at start. The buffering wait
and the SponsorBlock skip are advanced on this cadence.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `tick_buffering_wait` (private) | `async fn tick_buffering_wait(state: &RoomHub, room: &str, cached: &RoomState)` | Evaluates `evaluate_wait` on a clone first; a no-change tick writes nothing. A change is persisted with a CAS `update_room` re-evaluating on the live record. Save failure → `debug!`. |
| `tick_sponsor` (private) | `async fn tick_sponsor(...)` | Same shape for `evaluate_skip`. |
| `ensure_started` | `fn ensure_started(room_id: &str, state: RoomHub)` | `registry.claim_ticker` gate, then spawns the loop. |

Loop body: `interval(250 ms)` with `MissedTickBehavior::Delay`; break when
draining or when the registry says the room is empty; read the cache (`None` →
continue); baseline `last_revision` on the first cached state (suppresses the
initial `room:control`); run wait and sponsor ticks when pending; emit
`presence:batch` on cadence; emit `room:control` when the structural revision
moved. On an empty room: `room_cache.evict(room)`, then `release_ticker_if_empty`;
if a join raced in, the subscriber is restarted and the loop continues. On
drain, the loop ends after `evict` and the `TickerClaim` drop releases the claim.

```mermaid
flowchart TD
  A[spawn from first join] --> B[ensure_subscriber]
  B --> C{250 ms tick}
  C -->|draining or room empty| Z[evict cache, release ticker]
  C --> D{cached state?}
  D -->|no| C
  D -->|yes| E[baseline revision once]
  E --> F{wait pending?}
  F -->|yes| G[evaluate wait + CAS write]
  F -->|no| H{sponsor pending?}
  G --> H
  H -->|yes| I[evaluate skip + CAS write]
  H -->|no| J{presence due?}
  I --> J
  J -->|yes| K[publish presence batch]
  J -->|no| L{revision moved?}
  K --> L
  L -->|yes| M[publish room control]
  L -->|no| C
  M --> C
```

---

## hub/playlist.rs — playlist commands and the resolve job

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `ResolveJob` | `struct { store: Store, fanout: Fanout, serve: WsConfig, room: String, actor: Option<String>, item_id: String }`, `Clone, Debug` | A lazy item waiting for its resolve. Carries its own handles so the worker never reads hub state a builder could replace. |
| `run_playlist_command` | `async fn(hub: &RoomHub, serve: &WsConfig, cmd: &PlaylistCommand, room: &str, actor: Option<&str>, now: i64, can_mutate: bool) -> Vec<Value>` | `live::begin_playlist_live`; error → that one event. Publishes the snapshot; on `SyncOutcome::Resolve` enqueues a `ResolveJob`. Returns `Vec::new()` on success (the sender gets nothing direct). |
| `run_resolve_job` | `async fn(job: ResolveJob)` | Worker side: `live::finish_playlist_resolve` (boxed); spawns the background duration/thumbnail jobs when present; routes each final event through `room_event`. |
| `room_event` (private) | `fn room_event(room, actor: Option<&str>, event: Value) -> FanoutEvent` | A `room:error` goes to the actor when there is one; everything else to the room. |
| `spawn_background_jobs` (private) | `fn spawn_background_jobs(store, fanout, serve, room, duration_job, thumbnail_job)` | Spawns one task: run the duration probe first; on success publish its snapshot and derive the thumbnail job from the saved state (a failed probe falls back to the job derived at resolve time); then run the thumbnail job and publish its snapshot. |

---

## hub/preview.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `run_preview` | `async fn run_preview(hub: &RoomHub, serve: &WsConfig, room: &str, caller_id: &str, url: &str) -> Vec<Value>` | Allow list; `preview::normalize_preview_input` (Jellyfin link → item page link); `validate_preview_url` with `SystemDns`; load the room (`room_not_found`/`internal` events) and canonicalize existing playlist URLs; `fetch_raw`; cap from `playlist_import_max_items`; `build_preview_entries`; `preview_jellyfin::mint_thumbnails`; new preview id; store the record (room, caller, entries, truncated, total); `save_preview` → `playlist:preview:result` or `internal`. Returns the events for the sender only. |
| `fetch_raw` (private) | `async fn fetch_raw(serve, url) -> Result<Vec<RawEntry>, Value>` | A configured Jellyfin link → `collection_raw_entries` (error mapped to its event); otherwise build `YtDlp` (`internal` on failure) and `fetch_flat_entries` (`fetch_error_event`). |

---

## hub/local_media.rs — local-file relay on the hub

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `ReadyMeta` | `struct { name: String, size_bytes: Option<u64>, content_type: Option<String> }` | Metadata of `local-media:ready`. |
| `accept_chunk_json` | `fn accept_chunk_json(hub, request_id, local_media_id, data, error) -> Vec<Value>` | `parse_chunk_payload`; delivers to the parked read; malformed → `invalid_payload` event. |
| `accept_chunk_frame` | `fn accept_chunk_frame(hub, frame: &[u8])` | `parse_chunk_frame`; malformed frames are dropped silently. |
| `deliver` (private) | `fn deliver(hub, outcome: ChunkOutcome)` | Completes the pending read with bytes or a provider error. |
| `mark_ready` | `async fn mark_ready(hub, room, owner, sock: SocketId, media_id, meta: ReadyMeta) -> Vec<Value>` | Writes `LocalMediaMeta` (`ready: true`), `media.owner_add`; failure → `internal`. Marks the provider table. Then CAS-updates the room with `local::apply_local_ready`; success publishes a snapshot; `Mutate(())`/`NotFound`/`Unavailable` are silent; other errors → `internal`. |
| `mark_unready` | `fn mark_unready(hub, room, media_id, sock)` | `providers.mark_unready`; viewer capabilities are kept (410 while offline). |
| `provider_socket_closed` | `fn provider_socket_closed(hub, sock)` | `providers.socket_gone(sock)` so a closed owner tab reads as offline. |
| `viewer_remint` | `async fn viewer_remint(hub, room: Option<&str>, user: Option<&str>, role: Role) -> Vec<Value>` | Missing room/user → `invalid_payload`. `issue_viewer_capability` → `session:capabilities` with the new `viewerToken`, or `internal`. |
| `attach_viewer_token` | `async fn attach_viewer_token(hub, room, user, direct: &mut [Value])` | Mints a viewer capability and patches every `session:capabilities` event in `direct`; silently does nothing on a mint failure or non-matching events. |

---

## hub/abr.rs — `local-media:abr:publish`

| Item | Signature | Behaviour |
| --- | --- | --- |
| `publish` | `async fn publish(hub, room, owner, parent_id, duration_sec: f64, variants: &[AbrVariant]) -> Vec<Value>` | `parse_abr_publish` (`invalid_payload`). Load meta; a meta row from another room → `invalid_payload`. Ownership: stored meta owner or `providers.owner_of(room, parent)`; else `unauthorized`. Applies ABR to the meta (or a synthetic ready meta), `meta_put` (`internal` on failure). CAS update: `structural_revision += 1`, `updated_at`, `restamp_abr_playable`. Success publishes a snapshot and returns `local-media:abr:ready`; `NotFound` → `room_not_found`; other → `internal`. |
| `restamp_abr_playable` (private) | `fn restamp_abr_playable(state: &mut RoomState, parent_id: &str)` | Every `local_file` playlist item with that `localMediaId` gets `playable_url = /api/media/local/{id}/hls`. |
