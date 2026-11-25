use bakawatch::shutdown::wait_for_shutdown_signal;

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
