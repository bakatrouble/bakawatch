//! Process-wide pacing for lazy playlist resolves (SYNC-281).
//!
//! Every queued resolve goes through one worker, so the shared external
//! sources (yt-dlp, Jellyfin) see at most one resolve start per `delay`,
//! whichever room asked. Pacing is start-to-start: the worker runs items one
//! at a time, in arrival order, and starts each item at least `delay` after
//! the previous item started. A slow item that already overran the delay
//! does not add a further wait: the next item starts as soon as it finishes.
//!
//! An item that arrives to an idle queue, with the delay already elapsed,
//! waits for nothing. That is the "run immediately" case: the worker's
//! post-run sleep already ran out while the queue sat empty, so the next
//! `recv` returns the moment the item is enqueued, with no separate code
//! path for it.

use std::future::Future;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;

/// Sender half of the paced queue. Cheap to clone; every clone feeds the
/// same worker, which stops once the last clone is dropped.
#[derive(Clone, Debug)]
pub struct ResolveQueue<J> {
    tx: mpsc::UnboundedSender<J>,
}

impl<J: Send + 'static> ResolveQueue<J> {
    /// Start the worker. `run` executes one job to completion; the worker
    /// awaits it before the next job. Must be called inside a Tokio runtime.
    #[must_use]
    pub fn spawn<F, Fut>(delay: Duration, run: F) -> Self
    where
        F: Fn(J) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let (tx, mut rx) = mpsc::unbounded_channel::<J>();
        tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                let started = Instant::now();
                run(job).await;
                if let Some(remaining) = delay.checked_sub(started.elapsed()) {
                    tokio::time::sleep(remaining).await;
                }
            }
        });
        Self { tx }
    }

    /// Hand a job to the worker. Returns at once; the job runs later.
    pub fn enqueue(&self, job: J) {
        if self.tx.send(job).is_err() {
            tracing::warn!("resolve queue worker stopped; queued resolve dropped");
        }
    }
}
