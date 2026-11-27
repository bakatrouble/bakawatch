//! One probe against a server that never finishes its response: the
//! [`PROBE_TIMEOUT`] budget expires, `probe_attached_pic` reports no picture,
//! and the cancelled future must kill the ffprobe child (the fork's async
//! command sets `kill_on_drop`).
//!
//! Kept in its own integration-test binary so the only `ffprobe` child of
//! this process is the one under test: the child is found through `/proc`
//! (parent pid + `comm`), never through PATH or a fake binary.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]

use std::path::Path;
use std::time::{Duration, Instant};

use bakawatch_media::ffprobe::probe_attached_pic;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// True when the `ffprobe` binary runs. This binary stays separate from the
/// unit tests (see the module docs), so it carries its own copy of the probe
/// that `tests/unit/support.rs` also provides.
fn ffprobe_available() -> bool {
    std::process::Command::new("ffprobe")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Budget for the child to appear after the probe starts.
const SPAWN_BUDGET: Duration = Duration::from_secs(5);
/// Budget for the killed child to disappear after the probe returns.
const EXIT_BUDGET: Duration = Duration::from_secs(10);

/// The probe budget expires on a stalled body, reports no picture, and the
/// child is killed by dropping the future (not by ffprobe exiting on its
/// own: it is still waiting on the connection a second after it starts).
#[tokio::test]
async fn timed_out_probe_kills_the_ffprobe_child() {
    if !ffprobe_available() {
        eprintln!("SKIP ffprobe timeout test: ffprobe not on PATH");
        return;
    }
    if !Path::new("/proc/self").is_dir() {
        eprintln!("SKIP ffprobe timeout test: /proc is not available");
        return;
    }

    let addr = stall_server().await;
    let url = url::Url::parse(&format!("http://{addr}/stalled.mp4")).expect("stall url");
    let probe = tokio::spawn(async move { probe_attached_pic(&url).await });

    let child = wait_for_child("ffprobe", SPAWN_BUDGET)
        .await
        .expect("ffprobe is spawned for the stalled URL");
    // The body never completes, so ffprobe is still blocked when the budget
    // expires; the drop, not a natural exit, must end it.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(is_alive(child), "ffprobe {child} exited before the budget");

    let picture = probe.await.expect("probe task joins");
    assert_eq!(picture, None, "a timed-out probe reports no picture");
    wait_until_dead(child, EXIT_BUDGET).await;
}

/// Serve one connection that announces a 100 MB body, sends a little of it,
/// and then holds the connection open well past the probe budget.
async fn stall_server() -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("stall listener");
    let addr = listener.local_addr().expect("stall addr");
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("stall accept");
        let mut request = [0u8; 1024];
        let _ = socket.read(&mut request).await;
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: video/mp4\r\ncontent-length: 100000000\r\n\r\n",
            )
            .await
            .expect("stall headers");
        socket
            .write_all(&[0u8; 4096])
            .await
            .expect("stall body start");
        tokio::time::sleep(Duration::from_secs(120)).await;
    });
    addr
}

/// Wait until a process named `name` has this test process as its parent.
async fn wait_for_child(name: &str, budget: Duration) -> Option<u32> {
    let deadline = Instant::now() + budget;
    loop {
        if let Some(pid) = children_named(name).into_iter().next() {
            return Some(pid);
        }
        if Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Assert the child is gone (exited or reaped) within `budget`.
async fn wait_until_dead(pid: u32, budget: Duration) {
    let deadline = Instant::now() + budget;
    while is_alive(pid) {
        assert!(
            Instant::now() < deadline,
            "ffprobe child {pid} still running after the probe timed out"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Direct children of this process whose `comm` is `name`.
fn children_named(name: &str) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let self_pid = std::process::id();
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse().ok()) else {
            continue;
        };
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if comm.trim() == name && parent_pid(pid) == Some(self_pid) {
            found.push(pid);
        }
    }
    found
}

/// Parent pid from `/proc/<pid>/status`, if the process exists.
fn parent_pid(pid: u32) -> Option<u32> {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("PPid:")?.trim().parse().ok())
}

/// False once the process is gone or a zombie awaiting reaping.
fn is_alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
}
