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
//! waits for nothing. That is the "run immediately" case: the wait is
//! computed from the last start, so an empty backlog past the window yields
//! zero wait without a separate code path.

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
            let mut last_start: Option<Instant> = None;
            while let Some(job) = rx.recv().await {
                if let Some(previous) = last_start {
                    let due = previous + delay;
                    if due > Instant::now() {
                        tokio::time::sleep_until(due).await;
                    }
                }
                last_start = Some(Instant::now());
                run(job).await;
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    const DELAY: Duration = Duration::from_millis(120);

    /// `(id, started, finished)` for every job that ran.
    type Log = Arc<Mutex<Vec<(u32, Instant, Instant)>>>;

    #[derive(Clone, Debug)]
    struct Job {
        id: u32,
        hold: Duration,
        log: Log,
    }

    fn job(id: u32, hold: Duration, log: &Log) -> Job {
        Job {
            id,
            hold,
            log: Arc::clone(log),
        }
    }

    fn queue() -> ResolveQueue<Job> {
        ResolveQueue::spawn(DELAY, |job: Job| async move {
            let started = Instant::now();
            tokio::time::sleep(job.hold).await;
            job.log
                .lock()
                .expect("log lock")
                .push((job.id, started, Instant::now()));
        })
    }

    async fn wait_for(log: &Log, id: u32) {
        for _ in 0..300 {
            if log
                .lock()
                .expect("log lock")
                .iter()
                .any(|entry| entry.0 == id)
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("job {id} never ran");
    }

    fn span(log: &Log, id: u32) -> (Instant, Instant) {
        let entries = log.lock().expect("log lock");
        let entry = entries.iter().find(|entry| entry.0 == id).expect("job ran");
        (entry.1, entry.2)
    }

    #[tokio::test]
    async fn first_resolve_on_cold_queue_runs_immediately() {
        let log = Log::default();
        let queue = queue();
        let enqueued = Instant::now();
        queue.enqueue(job(1, Duration::ZERO, &log));
        wait_for(&log, 1).await;
        let (started, _) = span(&log, 1);
        assert!(
            started.duration_since(enqueued) < DELAY / 2,
            "cold queue starts the first resolve at once"
        );
    }

    #[tokio::test]
    async fn resolve_enqueued_while_one_in_flight_waits_out_the_delay() {
        let log = Log::default();
        let queue = queue();
        queue.enqueue(job(1, Duration::from_millis(20), &log));
        queue.enqueue(job(2, Duration::ZERO, &log));
        wait_for(&log, 2).await;
        let (first_started, _) = span(&log, 1);
        let (second_started, _) = span(&log, 2);
        let gap = second_started.duration_since(first_started);
        assert!(gap >= DELAY, "start-to-start gap {gap:?} below the delay");
        assert!(gap < DELAY * 4, "second resolve stalled: {gap:?}");
    }

    #[tokio::test]
    async fn resolve_after_the_window_on_idle_queue_runs_immediately() {
        let log = Log::default();
        let queue = queue();
        queue.enqueue(job(1, Duration::ZERO, &log));
        wait_for(&log, 1).await;
        tokio::time::sleep(DELAY * 2).await;
        let enqueued = Instant::now();
        queue.enqueue(job(2, Duration::ZERO, &log));
        wait_for(&log, 2).await;
        let (started, _) = span(&log, 2);
        assert!(
            started.duration_since(enqueued) < DELAY / 2,
            "idle queue past the window starts at once"
        );
    }

    #[tokio::test]
    async fn overrunning_resolve_adds_no_extra_delay_to_the_next() {
        let log = Log::default();
        let queue = queue();
        // The first resolve outlasts the delay several times over.
        queue.enqueue(job(1, DELAY * 3, &log));
        queue.enqueue(job(2, Duration::ZERO, &log));
        wait_for(&log, 2).await;
        let (_, first_finished) = span(&log, 1);
        let (second_started, _) = span(&log, 2);
        let lag = second_started.duration_since(first_finished);
        assert!(
            lag < DELAY / 2,
            "next resolve waited {lag:?} after the overrun finished"
        );
    }

    #[tokio::test]
    async fn backlog_runs_in_arrival_order_with_each_start_paced() {
        let log = Log::default();
        let queue = queue();
        for id in 1..=3 {
            queue.enqueue(job(id, Duration::ZERO, &log));
        }
        wait_for(&log, 3).await;
        let starts: Vec<Instant> = (1..=3).map(|id| span(&log, id).0).collect();
        for pair in starts.windows(2) {
            assert!(pair[1].duration_since(pair[0]) >= DELAY, "paced start");
        }
    }
}
