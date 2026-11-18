//! Lock-TTL heartbeat (N02, PLAN §4).
//!
//! [`HeartbeatGuard`] renews a held lock or resolve lease on a timer until
//! it is dropped or stopped, so a finished extract or resolve never leaks
//! a heartbeat task. Used by the extract [`lock`](super::lock) and the
//! resolve [`lease`](super::lease), which share the same heartbeat rule.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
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

#[cfg(test)]
mod tests {
    use super::*;

    use super::kevy_store::KevyStore;
    #[tokio::test]
    async fn heartbeat_renews_and_stops_on_drop() {
        let backend = KevyStore::default();
        assert!(backend.try_acquire("k", "t", 30).await.expect("acquire"));
        let guard = HeartbeatGuard::start(
            backend.clone(),
            "k".to_owned(),
            "t".to_owned(),
            30,
            Duration::from_millis(20),
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            backend.renew_count() >= 2,
            "heartbeat must renew, got {}",
            backend.renew_count()
        );
        drop(guard);
        let frozen = backend.renew_count();
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(
            backend.renew_count(),
            frozen,
            "drop must stop the heartbeat"
        );
    }
}
