//! Server-side duration probe for items with no known length (SYNC-152).
//!
//! Direct-file playlist items resolved without metadata (the native fast
//! path in [`crate::media::resolve`] sets `duration_secs: None`) leave the
//! queue's `ended` check (SYNC-151, [`crate::realtime::playback`]) and the
//! thumbnail frame offset ([`crate::media::thumbnail::offset_secs`]) without
//! a duration. This module reads the length with a bounded `ffprobe` call:
//! ffprobe seeks over HTTP, so it reads the moov box wherever it sits
//! (measured ~0.44 s on the BBB test URL, reading only part of the file).
//!
//! Security mirrors the thumbnail path: the fetch URL passes the same SSRF
//! gate ([`assert_public_http_url_resolved_with_allowlist`]) **before**
//! anything spawns, and ffprobe reads the checked URL directly with
//! `-protocol_whitelist http,https,tls,tcp`. Note the same DNS-rebind window
//! as the thumbnail path: the hostname is resolved for the gate, then
//! resolved again by ffprobe's own HTTP client, so a hostile DNS could
//! answer differently between the two lookups. The thumbnail path has the
//! identical gap; no new mechanism is introduced here.
//!
//! Bounds: `-probesize 5M`, `-analyzeduration 5M` (µs), an I/O timeout on
//! the HTTP read, and a [`DURATION_TIMEOUT`] process budget. Servers without
//! Range support make ffprobe read the whole file: the probesize cap and the
//! timeout bound that read, and any failure (timeout, unparsable output) is
//! `Err` — the caller leaves the item unchanged.

use std::time::Duration;

use crate::media::url_safety::AllowList;
use crate::media::url_safety::assert_public_http_url_resolved_with_allowlist;
use crate::media::url_safety::dns::DnsLookup;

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
mod tests;
