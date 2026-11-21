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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn concurrency_limiter_caps_inflight_work() {
        let sem = Arc::new(Semaphore::new(2));
        let inflight = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));

        let mut handles = Vec::new();
        for _ in 0..6 {
            let (sem, inflight, peak) = (sem.clone(), inflight.clone(), peak.clone());
            handles.push(tokio::spawn(async move {
                with_slot(&sem, Duration::from_secs(10), 10_000, async move {
                    let now = inflight.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::task::yield_now().await;
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    inflight.fetch_sub(1, Ordering::SeqCst);
                    Ok::<(), YtDlpError>(())
                })
                .await
            }));
        }
        for h in handles {
            h.await.expect("task panicked").expect("slot failed");
        }
        assert_eq!(peak.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn timeout_fires_on_hung_extract() {
        let sem = Semaphore::new(1);
        let err = with_slot(
            &sem,
            Duration::from_millis(50),
            50,
            std::future::pending::<Result<(), YtDlpError>>(),
        )
        .await
        .expect_err("pending future must time out");
        assert!(matches!(err, YtDlpError::Timeout { timeout_ms: 50 }));
    }

    #[tokio::test]
    async fn extract_error_passes_through_untouched() {
        let sem = Semaphore::new(1);
        let err = with_slot(&sem, Duration::from_secs(10), 10_000, async move {
            Err::<(), YtDlpError>(YtDlpError::Extract("nope".to_owned()))
        })
        .await
        .expect_err("extract error must propagate");
        assert!(matches!(err, YtDlpError::Extract(_)));
    }
}
