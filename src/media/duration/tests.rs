//! Unit + integration coverage for the ffprobe duration read (SYNC-152).

use std::sync::atomic::{AtomicU64, Ordering};

use super::{DurationError, ffprobe_available, probe_duration};
use crate::media::proxy::SystemDns;
use crate::media::url_safety::AllowList;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// Unique scratch dir per test (parallel-safe within one process).
fn scratch_dir(name: &str) -> std::path::PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!(
        "bakasync-duration-{name}-{}-{seq}",
        std::process::id()
    ))
}

/// False (with a loud skip, not a silent pass) when ffprobe is unavailable.
async fn require_ffprobe() -> bool {
    if !ffprobe_available() {
        eprintln!("SKIP duration fixture test: ffprobe not on PATH");
        return false;
    }
    true
}

/// `127.0.0.1` allowlist entry for the loopback fixture servers.
fn loopback_allow() -> AllowList {
    AllowList::from_entries(&["127.0.0.1".to_owned()]).expect("loopback allowlist parses")
}

/// Serve `bytes` over HTTP on loopback; returns the file URL.
async fn serve_bytes(bytes: Vec<u8>) -> String {
    let app = axum::Router::new().route(
        "/video.mp4",
        axum::routing::get(move || {
            let bytes = bytes.clone();
            async move { ([(axum::http::header::CONTENT_TYPE, "video/mp4")], bytes) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fixture listener");
    let addr = listener.local_addr().expect("fixture addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("fixture serves");
    });
    format!("http://{addr}/video.mp4")
}

/// Render a 3 s testsrc mp4 at a scratch dir; returns its bytes.
async fn render_video_bytes() -> Vec<u8> {
    let dir = scratch_dir("render");
    tokio::fs::create_dir_all(&dir).await.expect("scratch dir");
    let video = dir.join("video.mp4");
    let path = video.to_str().expect("utf8 video path").to_owned();
    let status = tokio::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=10:duration=3",
            "-pix_fmt",
            "yuv420p",
            &path,
        ])
        .status()
        .await
        .expect("ffmpeg spawns");
    assert!(status.success(), "ffmpeg renders the fixture");
    tokio::fs::read(&video).await.expect("fixture bytes")
}

#[tokio::test]
async fn ssrf_gate_blocks_private_before_ffprobe_runs() {
    let err = probe_duration(
        "http://127.0.0.1:9/private.mp4",
        &AllowList::empty(),
        &SystemDns,
    )
    .await
    .expect_err("loopback must be blocked");
    assert!(
        matches!(err, DurationError::Blocked(_)),
        "expected the SSRF block before any ffprobe spawn, got {err:?}"
    );
}

#[tokio::test]
async fn relay_path_never_reaches_ffprobe() {
    // Same-origin proxy paths are not http(s): the gate rejects the scheme
    // before anything spawns, so relay items can never be probed.
    let err = probe_duration("/api/media/proxy/token123", &loopback_allow(), &SystemDns)
        .await
        .expect_err("relative proxy paths must be rejected");
    assert!(
        matches!(err, DurationError::Blocked(_)),
        "expected the SSRF block for relay paths, got {err:?}"
    );
}

#[tokio::test]
async fn served_fixture_reports_its_length() {
    if !require_ffprobe().await {
        return;
    }
    let url = serve_bytes(render_video_bytes().await).await;
    let secs = probe_duration(&url, &loopback_allow(), &SystemDns)
        .await
        .expect("ffprobe reads the served fixture");
    assert!(
        (secs - 3.0).abs() < 0.5,
        "a 3 s fixture must probe near 3 s, got {secs}"
    );
}

#[tokio::test]
async fn garbage_bytes_yield_unknown_not_a_duration() {
    if !require_ffprobe().await {
        return;
    }
    let url = serve_bytes(b"this is not a media file".to_vec()).await;
    let err = probe_duration(&url, &loopback_allow(), &SystemDns)
        .await
        .expect_err("non-media bytes must not produce a duration");
    assert!(
        matches!(err, DurationError::Probe(_)),
        "expected a probe failure, got {err:?}"
    );
}
