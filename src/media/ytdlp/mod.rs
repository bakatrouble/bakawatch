//! yt-dlp metadata wrapper (T16).
//!
//! Thin layer over the `yt-dlp =2.10` crate used by the remote media
//! pipeline (PLAN §2.5). What this module owns:
//!
//! * building the crate [`yt_dlp::Downloader`] from [`YtDlpConfig`], which
//!   carries the already-parsed `ServeConfig` values (no second env lookup);
//! * bounding extraction concurrency ([`tokio::sync::Semaphore`]) and
//!   wall-clock time ([`tokio::time::timeout`]) around every extract;
//! * passing the proxy to the crate via [`yt_dlp::client::proxy::ProxyConfig`];
//! * enabling the crate `cache-redis` backend against the Valkey URL. The
//!   crate's own keys already live under `yt-dlp:*`, separate from the app
//!   `room:`/`media:`/`user:` keys (PLAN §9 caveat);
//! * registering a [`metrics::MetricsHook`] plus the crate `statistics`
//!   tracker, exposed for `/api/health` later.
//!
//! What this module deliberately does NOT do:
//!
//! * no auto-install, no `update_downloader` (pinned `YTDLP_BIN`, PLAN §9);
//! * no ladder selection (T19) and no caption shaping (N03);
//!   [`runner::VideoInfo`] only carries the fields those need;
//! * single-flight extract locks ([`lock`]), the 60 s negative failure
//!   cache ([`neg_cache`]), resolve leases ([`lease`]), and the reclaim
//!   pass ([`reclaim`]) for `media:ytdlp:lock:{hash}` /
//!   `media:ytdlp:resolve-lease:{room}:{item}` /
//!   `media:ytdlp:pending-resolves` / `media:ytdlp:neg:{hash}` (PLAN §4).

pub mod error;
pub mod fake;
pub mod gate;
pub mod heartbeat;
pub mod lease;
pub mod lock;
pub mod metrics;
pub mod neg_cache;
pub mod reclaim;
pub mod runner;

pub use error::YtDlpError;
pub use fake::FakeKv;
pub use gate::with_slot;
pub use heartbeat::HeartbeatGuard;
pub use lease::{LeaseBackend, ResolveLease, encode_pending_member, parse_pending_member};
pub use lock::{
    LockBackend, LockError, extract_failover_wait_ms, heartbeat_interval, lock_heartbeat_ttl_secs,
    with_extract_lock,
};
pub use metrics::{HookCounters, MetricsHook, YtDlpMetrics};
pub use neg_cache::{GuardedExtractError, NegCacheBackend, fetch_with_neg_cache};
pub use reclaim::{
    ReclaimDecision, ReclaimOutcome, reclaim_abandoned_resolves, spawn_reclaim_task,
    spawn_reclaim_task_with_shutdown,
};
pub use runner::{FormatInfo, VideoInfo, YtDlp, YtDlpConfig};
