//! Single error enum for the yt-dlp wrapper.

use thiserror::Error;

/// All failures produced by [`crate::media::ytdlp`].
#[derive(Debug, Error)]
pub enum YtDlpError {
    /// The crate `Downloader` could not be built (bad paths, cache backend
    /// unreachable, …). The message is the crate error's display string.
    #[error("failed to build yt-dlp downloader: {0}")]
    Build(String),

    /// No semaphore permit could be acquired because the limiter was closed.
    /// This cannot happen in normal use: the semaphore lives inside
    /// [`crate::media::ytdlp::YtDlp`] and is never closed.
    #[error("yt-dlp concurrency limiter closed")]
    LimiterClosed,

    /// An extract exceeded `YTDLP_TIMEOUT_MS`.
    #[error("yt-dlp extract timed out after {timeout_ms} ms")]
    Timeout {
        /// The configured `YTDLP_TIMEOUT_MS` value that was exceeded.
        timeout_ms: u64,
    },

    /// The yt-dlp binary or the crate reported a failure for this URL.
    /// The message is the underlying error's display string.
    #[error("yt-dlp extract failed: {0}")]
    Extract(String),
}
