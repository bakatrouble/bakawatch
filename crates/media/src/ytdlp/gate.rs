//! Concurrency + timeout gate for every yt-dlp extract.
//!
//! [`with_slot`] holds one [`Semaphore`] permit (sized by
//! `YTDLP_MAX_CONCURRENT`) and bounds the future with
//! [`tokio::time::timeout`] at `YTDLP_TIMEOUT_MS`. Unit tests exercise it
//! with fake futures so no yt-dlp binary or network is needed.

use std::future::Future;
use std::time::Duration;

use tokio::sync::Semaphore;

use super::error::YtDlpError;

/// Run `fut` holding one semaphore permit, bounded by `timeout`.
pub async fn with_slot<F, T>(
    semaphore: &Semaphore,
    timeout: Duration,
    timeout_ms: u64,
    fut: F,
) -> Result<T, YtDlpError>
where
    F: Future<Output = Result<T, YtDlpError>>,
{
    let _permit = semaphore
        .acquire()
        .await
        .map_err(|_| YtDlpError::LimiterClosed)?;
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| YtDlpError::Timeout { timeout_ms })?
}
