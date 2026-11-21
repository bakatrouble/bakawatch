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

#[cfg(test)]
mod tests {
    use super::wait_for_shutdown_signal;

    /// SIGTERM to this process resolves the shutdown future (manual path:
    /// `kill -TERM <pid>` against a running server, then sockets drain).
    #[cfg(unix)]
    #[tokio::test]
    async fn sigterm_resolves_shutdown_signal() {
        let waiter = tokio::spawn(wait_for_shutdown_signal());
        // Let the spawned future install its signal handlers first: an
        // earlier SIGTERM would hit the default disposition and kill us.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let status = std::process::Command::new("kill")
            .args(["-TERM", &std::process::id().to_string()])
            .status()
            .expect("kill runs");
        assert!(status.success(), "SIGTERM delivery failed");
        tokio::time::timeout(std::time::Duration::from_secs(5), waiter)
            .await
            .expect("SIGTERM must resolve the shutdown future")
            .expect("waiter joins");
    }
}
