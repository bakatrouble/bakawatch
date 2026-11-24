//! Server-side duration probe for items with no known length.
//!
//! Direct-file playlist items resolved without metadata (the native fast path
//! in [`crate::resolve`] sets `duration_secs: None`) leave the queue's `ended`
//! check and the thumbnail frame offset
//! ([`crate::thumbnail::keys::offset_secs`]) without a duration. This module
//! reads the length with a bounded `ffprobe` call: ffprobe seeks over HTTP, so
//! it reads the moov box wherever it sits (measured ~0.44 s on the BBB test
//! URL, reading only part of the file).
//!
//! Security mirrors the thumbnail path:
//! the fetch URL passes the same SSRF gate
//! ([`assert_public_http_url_resolved_with_allowlist`]) **before** anything
//! spawns, and ffprobe reads the checked URL directly with `-protocol_whitelist
//! http,https,tls,tcp`. Note the same DNS-rebind window as the thumbnail path:
//! the hostname is resolved for the gate, then resolved again by ffprobe's own
//! HTTP client, so a hostile DNS could answer differently between the two
//! lookups. The thumbnail path has the identical gap; no new mechanism is
//! introduced here.
//!
//! Bounds: `-probesize 5M`, `-analyzeduration 5M` (µs), an
//! I/O timeout on the HTTP read, and a [`DURATION_TIMEOUT`] process budget.
//! Servers without Range support make ffprobe read the whole file: the
//! probesize cap and the timeout bound that read, and any failure (timeout,
//! unparsable output) is `Err` — the caller leaves the item unchanged.

use std::time::Duration;

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_egress::guard::assert_public_http_url_resolved_with_allowlist;

/// Process budget for one `ffprobe` duration read (spawn + container parse).
pub const DURATION_TIMEOUT: Duration = Duration::from_secs(15);
/// ffprobe HTTP I/O timeout, in microseconds (`-timeout` takes µs).
const FFPROBE_IO_TIMEOUT_USEC: &str = "10000000";
/// Container bytes ffprobe may buffer before giving up (`-probesize`).
const PROBE_SIZE: &str = "5M";
/// Container analysis budget, in microseconds (`-analyzeduration`).
const ANALYZE_DURATION_USEC: &str = "5000000";
/// Largest duration accepted as sane: 24 h, like the local-add bound.
pub const MAX_DURATION_SECS: f64 = 86_400.0;

/// Why a duration probe failed. `Blocked` fires before ffprobe spawns, so
/// the SSRF gate rejects private addresses without running anything.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DurationError {
    /// The fetch URL failed the SSRF gate.
    #[error("blocked URL: {0}")]
    Blocked(String),
    /// ffprobe failed, timed out, or reported no parsable duration.
    #[error("probe failed: {0}")]
    Probe(String),
}

/// True when the `ffprobe` binary runs (checked once per call; a missing
/// binary is a plain probe failure, leaving the item unchanged).
#[must_use]
pub fn ffprobe_available() -> bool {
    std::process::Command::new("ffprobe")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Container duration in seconds for the file at `fetch_url`, or why the
/// probe failed. `fetch_url` is SSRF-checked first; ffprobe then reads the
/// checked URL directly with the whitelist and size budgets above. Any
/// failure is a plain error for the caller to swallow: a failed probe is a
/// no-op on the item.
pub async fn probe_duration(
    fetch_url: &str,
    allow: &AllowList,
    dns: &(dyn DnsLookup + Send + Sync),
) -> Result<f64, DurationError> {
    let checked = assert_public_http_url_resolved_with_allowlist(fetch_url, dns, allow)
        .map_err(|e| DurationError::Blocked(e.to_string()))?;
    let child = tokio::process::Command::new("ffprobe")
        .args([
            "-hide_banner",
            "-v",
            "error",
            "-probesize",
            PROBE_SIZE,
            "-analyzeduration",
            ANALYZE_DURATION_USEC,
            "-timeout",
            FFPROBE_IO_TIMEOUT_USEC,
            "-protocol_whitelist",
            "http,https,tls,tcp",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
            checked.as_str(),
        ])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| DurationError::Probe(format!("ffprobe unavailable: {e}")))?;
    let out = tokio::time::timeout(DURATION_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| DurationError::Probe("ffprobe timed out".to_owned()))?
        .map_err(|e| DurationError::Probe(format!("ffprobe wait failed: {e}")))?;
    if !out.status.success() {
        return Err(DurationError::Probe(format!(
            "ffprobe exited with {}",
            out.status
        )));
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let secs: f64 = raw
        .trim()
        .parse()
        .map_err(|_| DurationError::Probe(format!("unparsable duration: {raw:?}")))?;
    if secs.is_finite() && secs > 0.0 && secs <= MAX_DURATION_SECS {
        Ok(secs)
    } else {
        Err(DurationError::Probe(format!(
            "duration out of range: {raw:?}"
        )))
    }
}

#[cfg(test)]
mod tests {
    //! Unit + integration coverage for the ffprobe duration read.

    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{DurationError, ffprobe_available, probe_duration};
    use bakawatch_egress::dns::SystemDns;
    use bakawatch_egress::guard::AllowList;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    /// Unique scratch dir per test (parallel-safe within one process).
    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "bakawatch-duration-{name}-{}-{seq}",
            std::process::id()
        ))
    }

    /// False (with a loud skip, not a silent pass) when ffprobe is unavailable.
    fn require_ffprobe() -> bool {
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
        if !require_ffprobe() {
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
        if !require_ffprobe() {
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
}
