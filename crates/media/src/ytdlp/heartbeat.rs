//! Lock-TTL heartbeat (N02, PLAN §4).
//!
//! [`HeartbeatGuard`] renews a held lock or resolve lease on a timer until
//! it is dropped or stopped, so a finished extract or resolve never leaks
//! a heartbeat task. Used by the extract [`lock`](super::lock) and the
//! resolve [`lease`](super::lease), which share the same heartbeat rule.
use std::time::Duration;

use super::lock::LockBackend;

/// Renews a held key on a timer until dropped. Dropping aborts the task,
/// so a finished extract or resolve never leaks a heartbeat.
pub struct HeartbeatGuard {
    task: Option<tokio::task::JoinHandle<()>>,
}

impl HeartbeatGuard {
    /// Spawn the heartbeat; [`Drop`] (or [`stop`](Self::stop)) ends it.
    pub fn start<B>(
        backend: B,
        key: String,
        token: String,
        ttl_secs: u64,
        interval: Duration,
    ) -> Self
    where
        B: LockBackend + Clone + Send + 'static,
    {
        let task = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                match backend.renew(&key, &token, ttl_secs).await {
                    Ok(true) => {}
                    Ok(false) => tracing::warn!(
                        lock_key = %key,
                        "yt-dlp lock lost during heartbeat"
                    ),
                    Err(_) => tracing::warn!(
                        lock_key = %key,
                        "yt-dlp lock heartbeat failed"
                    ),
                }
            }
        });
        Self { task: Some(task) }
    }

    /// Stop the heartbeat now (same as dropping).
    pub fn stop(mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Drop for HeartbeatGuard {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
