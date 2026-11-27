# yt-dlp wrapper

Files: `crates/media/src/ytdlp/mod.rs`, `runner.rs`, `format_info.rs`,
`error.rs`, `gate.rs`, `heartbeat.rs`, `lock.rs`, `locked.rs`, `neg_cache.rs`,
`lease.rs`, `reclaim.rs`, `metrics.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `mod.rs` | module inventory, re-exports | the submodules |
| `runner.rs` | `YtDlp`, `YtDlpConfig`, `VideoInfo`, `video_author` | `yt_dlp` (`Downloader`, `Libraries`, `ProxyConfig`, `ProxyType`, `Subtitle`, `Chapter`), `tokio::sync::Semaphore`, `gate`, `metrics`, `error` |
| `format_info.rs` | `FormatInfo` | `yt_dlp::model::format::Format` |
| `error.rs` | `YtDlpError` | `thiserror` |
| `gate.rs` | `with_slot` | `tokio::sync::Semaphore`, `tokio::time` |
| `heartbeat.rs` | `HeartbeatGuard` | `bakawatch_store::Store`, `tokio` |
| `lock.rs` | extract-level single flight | `bakawatch_store` (`Store`, `valkey::{StoreError, keys}`, `leases::{…}`), `heartbeat` |
| `locked.rs` | live `Extractor` wrapper and crate-cache reader | `lock`, `runner::VideoInfo`, `bakawatch_store` (`Store`, `tokens::url_sha256_hex`, `valkey::StoreError`), `yt_dlp::cache` (`VideoBackend`, `RedisVideoCache`), `resolve::{Extractor, ExtractFailure}` |
| `neg_cache.rs` | 60 s negative cache | `bakawatch_store` (`Store`, `valkey::StoreError`) |
| `lease.rs` | `ResolveLease` | `bakawatch_store` (`Store`, `valkey::{StoreError, keys}`, `leases::{…}`), `heartbeat` |
| `reclaim.rs` | abandoned-lease reclaim pass and spawners | `bakawatch_store` (`Store`, `valkey::{StoreError, keys}`, `leases::{…}`), `tokio` |
| `metrics.rs` | hook counters and snapshot | `yt_dlp::events` (`DownloadEvent`, `EventFilter`, `EventHook`, `HookResult`), `serde`, atomics |

Thin layer over the `yt-dlp` crate: build one `Downloader`, bound concurrency
and wall-clock time, pass the egress proxy, enable the crate `cache-redis`
backend, and register metrics. It never auto-installs or updates the binary.

## `ytdlp/mod.rs`

Module declarations and re-exports:

```rust
pub mod error; pub mod format_info; pub mod gate; pub mod heartbeat;
pub mod lease; pub mod lock; pub mod locked; pub mod metrics; pub mod neg_cache;
pub mod reclaim; pub mod runner;

pub use error::YtDlpError;
pub use gate::with_slot;
pub use heartbeat::HeartbeatGuard;
pub use lease::{ResolveLease, encode_pending_member, parse_pending_member};
pub use lock::{LockError, extract_failover_wait_ms, heartbeat_interval,
    lock_heartbeat_ttl_secs, with_extract_lock};
pub use metrics::{HookCounters, MetricsHook};
pub use neg_cache::{GuardedExtractError, fetch_with_neg_cache};
pub use reclaim::{ReclaimDecision, ReclaimOutcome, reclaim_abandoned_resolves,
    spawn_reclaim_task, spawn_reclaim_task_with_shutdown};
pub use runner::{FormatInfo, VideoInfo, YtDlp, YtDlpConfig};
```

## `ytdlp/runner.rs`

### `YtDlpConfig`

`struct`, `Debug, Clone`.

| Field | Type | Meaning |
| --- | --- | --- |
| `ytdlp_bin` | `PathBuf` | Pinned binary |
| `ffmpeg_bin` | `PathBuf` | ffmpeg sibling of `ytdlp_bin`, else `ffmpeg`; the metadata-only paths never invoke it |
| `max_concurrent` | `usize` | Semaphore size |
| `timeout` | `Duration` | Per-extract budget |
| `timeout_ms` | `u64` | Same value, for the `Timeout` error payload |
| `proxy_url` | `Option<String>` | In-process egress URL; `None` in unit tests |
| `no_proxy` | `Vec<String>` | Always empty from `MediaArgs` (the egress applies `MEDIA__NO_PROXY`) |
| `valkey_url` | `Option<String>` | Crate `cache-redis` backend; `None` disables the persistent cache |

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `proxy_config` | `(&self) -> Option<ProxyConfig>` | `None` without a URL; `Socks5` for `socks5*`, `Https` for `https*`, else `Http`; copies `no_proxy` when non-empty | none | none |

### `VideoInfo`

`struct`, `Debug, Clone`. Fields: `title`, `author: Option<String>`,
`duration_secs: Option<i64>`, `is_live: bool`, `formats: Vec<FormatInfo>`,
`subtitles: Vec<Subtitle>`, `language: Option<String>`,
`extractor: String`, `chapters: Vec<Chapter>`.

| Function | Signature | Purpose |
| --- | --- | --- |
| `video_author` | `(channel, uploader) -> Option<String>` | Channel wins, uploader fallback, blank counts as absent |
| `impl From<yt_dlp::model::Video> for VideoInfo` | `(v) -> Self` | Flattens manual subtitles first (language keys sorted; a track without a code gets its key) then automatic captions via `Subtitle::from_automatic_caption` (keys sorted); maps formats, author, duration, live flag, language, extractor id, chapters |

No I/O in the conversion.

### `YtDlp`

`struct`, `Debug, Clone`: `downloader: yt_dlp::Downloader`,
`semaphore: Arc<Semaphore>`, `timeout: Duration`, `timeout_ms: u64`,
`hook: MetricsHook`.

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `build` | `async (cfg: &YtDlpConfig) -> Result<Self, YtDlpError>` | `Libraries::new(ytdlp_bin, ffmpeg_bin)`; scratch dir `std::env::temp_dir()/bakawatch-ytdlp`; builder with timeout and `--no-playlist`; proxy when configured; with a Valkey URL, `CacheConfig` with `cache_dir(scratch/cache)` and the Redis URL; builds the downloader; registers `MetricsHook` | Creates directories under the temp dir (the crate may), initialises the Redis cache backend (network to Valkey), reads the binary paths | `YtDlpError::Build` |
| `fetch_video_info` | `async (&self, url, format_args: &[String]) -> Result<VideoInfo, YtDlpError>` | Clones the downloader, `set_args(format_args)` on the clone (the crate takes args at builder time only), then `with_slot` around `fetch_video_infos(url)` | **spawns the yt-dlp subprocess** (via the crate), network through the egress, cache writes, semaphore permit, timer | `YtDlpError::Timeout`, `LimiterClosed`, `Extract` |
| `fetch_playlist` | `async (&self, url) -> Result<yt_dlp::model::playlist::Playlist, YtDlpError>` | Clone, clear the custom args (the shared handle carries `--no-playlist`), `with_slot` around `fetch_playlist_infos`; the crate runs `--flat-playlist` itself | subprocess, network, cache, permit, timer | as above |
| `metrics` | `(&self) -> YtDlpMetrics` | Hook counters | none | none |
| `statistics` | `(&self) -> &yt_dlp::stats::StatisticsTracker` | Crate statistics tracker (totals, rates, bounded history) | none | none |
| `statistics_json` | `async (&self) -> serde_json::Value` | The crate snapshot serialized as the crate's own serde JSON for `/api/health` | none | none |

## `ytdlp/format_info.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `FormatInfo` | `{ format_id, url: Option<String>, ext, height: Option<u32>, width: Option<u32>, video_codec, audio_codec, filesize: Option<i64>, language, format_note, audio_is_default: bool }` | Ladder/pairing input; `filesize` is the exact size, else approximate |
| `impl From<&yt_dlp::model::format::Format>` | `(f) -> Self` | Copies crate fields; `audio_is_default` is always `false` because the crate exposes no default-audio field, so live extracts are decided by the language/note signals |

No side effects, no errors.

## `ytdlp/error.rs`

`YtDlpError` (`thiserror::Error`):

| Variant | Message | Cause |
| --- | --- | --- |
| `Build(String)` | `failed to build yt-dlp downloader: {0}` | Bad paths, cache backend unreachable |
| `LimiterClosed` | `yt-dlp concurrency limiter closed` | Cannot happen in normal use (the semaphore lives inside `YtDlp`) |
| `Timeout { timeout_ms: u64 }` | `yt-dlp extract timed out after {timeout_ms} ms` | Budget exceeded |
| `Extract(String)` | `yt-dlp extract failed: {0}` | Binary or crate failure |

## `ytdlp/gate.rs`

```rust
pub async fn with_slot<F, T>(semaphore: &Semaphore, timeout: Duration,
    timeout_ms: u64, fut: F) -> Result<T, YtDlpError>
where F: Future<Output = Result<T, YtDlpError>>
```

Acquires one permit (`LimiterClosed` on a closed semaphore), then runs `fut`
under `tokio::time::timeout(timeout)`. Timeout → `YtDlpError::Timeout {
timeout_ms }`. The permit is held for the whole future. Side effects: a timer
and a semaphore wait. Tests use fake futures (no binary or network).

## `ytdlp/heartbeat.rs`

`HeartbeatGuard { task: Option<JoinHandle<()>> }`. Renews a held key on a
timer until dropped.

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `start` | `(store: Store, key: String, token: String, ttl_secs: u64, interval: Duration) -> Self` | **Spawns** an interval task (`MissedTickBehavior::Delay`). Each tick calls `store.leases.renew(&key, &token, ttl_secs)`; `Ok(false)` logs "yt-dlp lock lost during heartbeat", `Err` logs "yt-dlp lock heartbeat failed". The loop never exits on its own | task, Valkey writes every tick | none surfaced |
| `stop` | `(self)` | Aborts the task | aborts | none |
| `impl Drop` | `drop(&mut self)` | Aborts the task | aborts | none |

## `ytdlp/lock.rs`

Cluster-wide single-flight extract lock at `media:ytdlp:lock:{hash}`.

Re-exported from `bakawatch_store::leases`: `LOCK_WAIT_POLL`, `LockError`,
`extract_failover_wait_ms`, `fresh_lock_token`, `heartbeat_interval`,
`lock_heartbeat_ttl_secs`, `RELEASE_SCRIPT`, `RENEW_SCRIPT`.

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `release_lock` (private) | `async (store, lock_key, token)` | Best-effort `leases.release`; a failure only logs (TTL expiry reclaims) | Valkey | none surfaced |
| `run_as_holder` (private) | `async (store, lock_key, token, ttl_secs, read_ready, work) -> Result<T, LockError<StoreError, WE>>` | Starts the heartbeat, re-reads the cache once (a success may have landed while winning the lock), returns that hit, else runs `work`; stops the heartbeat and releases the lock in both cases | task, Valkey, caller's `work` | `LockError::Backend` / `LockError::Work` |
| `with_extract_lock_impl` | `async (store, url_hash, ttl_secs, wait_budget, poll, read_ready, work) -> Result<T, LockError<StoreError, WE>>` | Loop until the deadline: read the cache (hit → return), `try_acquire` with a fresh token (won → `run_as_holder`), else sleep `poll`. After the deadline, one final cache read, then `LockError::Timeout` | Valkey reads/writes, sleeps, heartbeat task, caller's `work` | `Backend`, `Work`, `Timeout` |
| `with_extract_lock` | `async (store, url_hash, timeout_ms, read_ready, work) -> Result<T, LockError<StoreError, WE>>` | Derives the TTL (`lock_heartbeat_ttl_secs(timeout_ms)`), budget (`extract_failover_wait_ms` = 2 × timeout + 15 s) and poll from the store helpers, then calls the impl | as above | as above |

`read_ready: FnMut() -> Future<Output = Result<Option<T>, StoreError>>` is the
shared cache read; `work: FnOnce() -> Future<Output = Result<T, WE>>` is the
extract. The live pipeline supplies both through
[`locked::LockedExtractor`]: `read_ready` reads the crate cache and `work` is
the wrapped `YtDlp::extract`.

```mermaid
sequenceDiagram
  participant W as waiter
  participant S as Store
  participant H as HeartbeatGuard
  W->>S: read cache
  alt hit
    S-->>W: value
  else miss
    W->>S: try_acquire token
    alt acquired
      W->>H: start(ttl, interval)
      W->>S: read cache again
      W->>W: work()
      H->>S: renew every interval
      W->>S: release
    else not acquired
      W->>W: sleep poll, retry until budget
    end
  end
```

## `ytdlp/locked.rs`

Live wiring of the lock into the T19 pipeline. `resolve::live::resolve_with`
opens the cache reader and passes `&LockedExtractor` where the pipeline takes
its `Extractor`.

| Item | Signature | Purpose |
| --- | --- | --- |
| `VideoCacheReader` | `struct { cache: RedisVideoCache }` | Read side of the crate's `yt-dlp:video:{hash}` cache; the crate writes it from `fetch_video_infos`. |
| `VideoCacheReader::connect` | `async (valkey_url: &str) -> Option<Self>` | Opens the Redis client; `None` when the connection fails, so the lock still works without cache hits. |
| `VideoCacheReader::read` (private) | `async (&self, url) -> Option<VideoInfo>` | `RedisVideoCache::get(url)` → `VideoInfo::from(Video)`; cache errors are logged and treated as a miss. |
| `LockedExtractor` | `struct { inner: &E, store: &Store, timeout_ms: u64, cache: Option<&VideoCacheReader> }` | Implements `resolve::Extractor`: hashes the shaped URL with `url_sha256_hex`, calls `with_extract_lock`, and maps `LockError` to `ExtractFailure`. |
| `impl Extractor for LockedExtractor` | `async extract(url, format_args) -> Result<VideoInfo, ExtractFailure>` | `read_ready` reads the crate cache when one is configured; `work` is the wrapped extract. Timeout → `"timed out waiting for another extract of this URL"`; backend failure → `"extract lock unavailable: ..."`. |

Same-URL extracts serialise cluster-wide and a waiter returns the holder's
cached metadata; different URLs still extract in parallel. The uncached stale
refresh (no `valkey_url`) has no cache reader, so waiters never hit a stale
entry.

## `ytdlp/neg_cache.rs`

60 s negative failure cache at `media:ytdlp:neg:{hash}`. Successes are never
stored here (the crate's `cache-redis` owns those keys).

| Item | Shape | Purpose |
| --- | --- | --- |
| `GuardedExtractError<EE>` | `enum { CachedFailure(String), Extract(EE), Backend(StoreError) }` | Live negative entry / fresh failure / cache backend failure |
| `impl Display` | `fmt` | `yt-dlp cached failure: …`, `yt-dlp extract failed: …`, `yt-dlp negative cache failed: …` |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `fetch_with_neg_cache` | `async <F, Fut, T, E>(store, url_hash, extract: F) -> Result<T, GuardedExtractError<E>>` | Reads `media.read_failure`; a live entry short-circuits with `CachedFailure` (no extract). Else runs `extract()`; a failure writes the `Debug` text with a 60 s TTL best-effort (`let _ =` so a cache write failure never masks the extract error) | Valkey read; on failure a write | `CachedFailure`, `Extract`, `Backend` |

## `ytdlp/lease.rs`

Resolve lease for one playlist item: `media:ytdlp:resolve-lease:{room}:{item}`,
plus a member `room\titem` in the `media:ytdlp:pending-resolves` SET so the
reclaim pass can find crashed holders.

`ResolveLease { store, room_id, item_id, token, heartbeat }`.
Re-exports `TRACK_SCRIPT`, `UNTRACK_SCRIPT`, `encode_pending_member`,
`parse_pending_member` from the store crate.

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `begin_with` | `async (store, room_id, item_id, ttl_secs, interval) -> Result<Self, StoreError>` | `track_pending(member, ttl_secs * 2)`, `write_lease(lease_key, token, ttl_secs)`, start the heartbeat | Valkey writes; **spawns the heartbeat task** | `StoreError` |
| `begin` | `async (store, room_id, item_id, timeout_ms) -> Result<Self, StoreError>` | Same with TTL/interval derived from `YTDLP_TIMEOUT_MS` | as above | as above |
| `finish` | `async (self) -> Result<(), StoreError>` | Drops the heartbeat, `release_lease` (token-checked), `untrack_pending` | Valkey writes | `StoreError` |

The reclaim index lives twice as long as one lease; the lease key itself is the
liveness signal.

## `ytdlp/reclaim.rs`

Members of `media:ytdlp:pending-resolves` whose lease key is gone lost their
holder. Re-exports `RESOLVE_ABANDONED`, `ReclaimDecision`, `ReclaimOutcome`,
`reclaim_interval_ms` from the store crate.

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `reclaim_abandoned_resolves` | `async <H, Fut>(store, on_abandoned: H) -> Result<ReclaimOutcome, StoreError>` where `H: FnMut(String, String) -> Fut`, `Fut: Future<Output = ReclaimDecision>` | For each member: count it; a malformed member is untracked and counted as dropped-malformed; a live lease is skipped; otherwise count abandoned and call `on_abandoned(room, item)`, tally the decision, then untrack the member | Valkey reads/writes; caller handler | `StoreError` |
| `spawn_reclaim_task` | `<H, Fut>(store, interval, on_abandoned) -> JoinHandle<()>` | **Spawns** an infinite loop: run the pass, log `info` when abandoned > 0, `warn` on error, sleep `interval`. Dropping the handle does not stop the loop | task, Valkey | none surfaced |
| `spawn_reclaim_task_with_shutdown` | same plus `shutdown: tokio::sync::watch::Receiver<bool>` | Breaks before a pass when shutdown is already set, and `select!`s the sleep against `shutdown.changed()` | task, Valkey | none surfaced |

## `ytdlp/metrics.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `HookCounters` | six `AtomicU64` (`video_fetched`, `video_fetch_failed`, `formats_selected`, `postprocess_started`, `postprocess_completed`, `postprocess_failed`), `Debug, Default` | Shared counters |
| `MetricsHook` | `{ counters: Arc<HookCounters> }`, `Clone` | Crate `EventHook`; clones share counters |

| Method | Signature | Purpose |
| --- | --- | --- |
| `HookCounters::snapshot` | `(&self) -> YtDlpMetrics` | Relaxed loads |
| `MetricsHook::new` / `Default` | `() -> Self` | Zeroed counters |
| `MetricsHook::metrics` | `(&self) -> YtDlpMetrics` | Snapshot |
| `impl EventHook::on_event` | `async (&self, &DownloadEvent) -> HookResult` | Increments the matching counter for `VideoFetched`, `VideoFetchFailed`, `FormatSelected`, `PostProcessStarted/Completed/Failed`; always `Ok(())` |
| `EventHook::filter` | `(&self) -> EventFilter` | Only those six event types |
| `EventHook::name` | `(&self) -> &'static str` | `"ytdlp_metrics_hook"` |

Counters are process-local atomics; no I/O, no errors.
