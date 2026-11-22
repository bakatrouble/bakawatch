//! Hook counters and the health-readable metrics snapshot.
//!
//! Two complementary sources feed `/api/health` later:
//!
//! * [`MetricsHook`]: a crate `EventHook` that counts the events named in
//!   PLAN §9 (`VideoFetched`, `FormatSelected`, `PostProcess*`). Registered
//!   on the `Downloader` at build time.
//! * the crate `statistics` tracker (auto-subscribed to the event bus by
//!   `DownloaderBuilder::build`), read via `Downloader::statistics()`.
//!   [`YtDlpMetrics`] carries our hook counters; callers pair it with the
//!   crate tracker's `snapshot()` for totals and rates.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use yt_dlp::events::{DownloadEvent, EventFilter, EventHook, HookResult};

/// Atomically updated counters, shared between the hook and readers.
#[derive(Debug, Default)]
pub struct HookCounters {
    video_fetched: AtomicU64,
    video_fetch_failed: AtomicU64,
    formats_selected: AtomicU64,
    postprocess_started: AtomicU64,
    postprocess_completed: AtomicU64,
    postprocess_failed: AtomicU64,
}

impl HookCounters {
    /// Snapshot the current counter values.
    pub fn snapshot(&self) -> YtDlpMetrics {
        let load = |v: &AtomicU64| v.load(Ordering::Relaxed);
        YtDlpMetrics {
            video_fetched: load(&self.video_fetched),
            video_fetch_failed: load(&self.video_fetch_failed),
            formats_selected: load(&self.formats_selected),
            postprocess_started: load(&self.postprocess_started),
            postprocess_completed: load(&self.postprocess_completed),
            postprocess_failed: load(&self.postprocess_failed),
        }
    }
}

/// Point-in-time metrics for `/api/health`. Serializable so the health
/// handler can embed it directly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct YtDlpMetrics {
    /// `VideoFetched` events seen since process start.
    pub video_fetched: u64,
    /// `VideoFetchFailed` events seen since process start.
    pub video_fetch_failed: u64,
    /// `FormatSelected` events seen since process start.
    pub formats_selected: u64,
    /// `PostProcessStarted` events seen since process start.
    pub postprocess_started: u64,
    /// `PostProcessCompleted` events seen since process start.
    pub postprocess_completed: u64,
    /// `PostProcessFailed` events seen since process start.
    pub postprocess_failed: u64,
}

/// Crate hook that feeds [`HookCounters`]. Clone shares the counters.
#[derive(Debug, Clone)]
pub struct MetricsHook {
    counters: Arc<HookCounters>,
}

impl MetricsHook {
    /// Create a hook writing into fresh (zeroed) counters.
    #[must_use]
    pub fn new() -> Self {
        Self {
            counters: Arc::new(HookCounters::default()),
        }
    }

    /// Read the counters without going through the wrapper.
    #[must_use]
    pub fn metrics(&self) -> YtDlpMetrics {
        self.counters.snapshot()
    }
}

impl Default for MetricsHook {
    fn default() -> Self {
        Self::new()
    }
}

#[yt_dlp::async_trait::async_trait]
impl EventHook for MetricsHook {
    async fn on_event(&self, event: &DownloadEvent) -> HookResult {
        match event {
            DownloadEvent::VideoFetched { .. } => {
                self.counters.video_fetched.fetch_add(1, Ordering::Relaxed);
            }
            DownloadEvent::VideoFetchFailed { .. } => {
                self.counters
                    .video_fetch_failed
                    .fetch_add(1, Ordering::Relaxed);
            }
            DownloadEvent::FormatSelected { .. } => {
                self.counters
                    .formats_selected
                    .fetch_add(1, Ordering::Relaxed);
            }
            DownloadEvent::PostProcessStarted { .. } => {
                self.counters
                    .postprocess_started
                    .fetch_add(1, Ordering::Relaxed);
            }
            DownloadEvent::PostProcessCompleted { .. } => {
                self.counters
                    .postprocess_completed
                    .fetch_add(1, Ordering::Relaxed);
            }
            DownloadEvent::PostProcessFailed { .. } => {
                self.counters
                    .postprocess_failed
                    .fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
        Ok(())
    }

    fn filter(&self) -> EventFilter {
        EventFilter::event_types(vec![
            "video_fetched",
            "video_fetch_failed",
            "format_selected",
            "post_process_started",
            "post_process_completed",
            "post_process_failed",
        ])
    }

    fn name(&self) -> &'static str {
        "ytdlp_metrics_hook"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fetched_event() -> DownloadEvent {
        DownloadEvent::VideoFetchFailed {
            url: "https://example.com/v".to_owned(),
            error: "boom".to_owned(),
            duration: std::time::Duration::from_secs(1),
        }
    }

    #[tokio::test]
    async fn hook_counts_matching_events() {
        let hook = MetricsHook::new();
        hook.on_event(&fetched_event())
            .await
            .expect("hook is infallible");
        hook.on_event(&fetched_event())
            .await
            .expect("hook is infallible");
        hook.on_event(&DownloadEvent::PostProcessFailed {
            input_path: "/tmp/x".into(),
            operation: yt_dlp::events::PostProcessOperation::EmbedThumbnail {
                thumbnail_path: "/tmp/t".into(),
            },
            error: "e".to_owned(),
        })
        .await
        .expect("hook is infallible");

        let m = hook.metrics();
        assert_eq!(m.video_fetch_failed, 2);
        assert_eq!(m.postprocess_failed, 1);
        assert_eq!(m.video_fetched, 0);
    }

    #[tokio::test]
    async fn hook_ignores_unrelated_events() {
        let hook = MetricsHook::new();
        hook.on_event(&DownloadEvent::DownloadProgress {
            download_id: 1,
            downloaded_bytes: 10,
            total_bytes: 100,
            speed_bytes_per_sec: 1.0,
            eta_seconds: None,
        })
        .await
        .expect("hook is infallible");
        assert_eq!(hook.metrics(), YtDlpMetrics::default());
    }
}
