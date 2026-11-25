//! Graceful shutdown signal: first of Ctrl-C (always) or SIGTERM (unix).
//!
//! Split from `main.rs` to keep it under the 400-line cap. SIGTERM arrives
//! without a terminal, so a Ctrl-C-only listener would hang past the
//! orchestrator's kill grace period and die uncleanly.

/// First of Ctrl-C (always) or SIGTERM (unix): the container stop signal.
pub async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    _ = terminate.recv() => {},
                    _ = tokio::signal::ctrl_c() => {},
                }
            }
            // Without a SIGTERM handler (restricted sandbox, fd exhaustion),
            // degrade to Ctrl-C only instead of failing the whole server.
            Err(error) => {
                tracing::warn!(%error, "SIGTERM handler unavailable; listening for Ctrl-C only");
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
