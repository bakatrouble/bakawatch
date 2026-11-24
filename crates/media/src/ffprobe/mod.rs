//! Every ffprobe read in the crate: binary availability, the container
//! duration, and the attached-picture stream index.
//!
//! Output is parsed with `easy-ffprobe` (`-print_format json`,
//! `-show_format`, `-show_streams`, `-v quiet`) instead of hand-written serde
//! structs. The workspace pins our fork's `working-copy` branch: it makes
//! `VideoStream.level` optional (ffprobe omits it for PNG/MJPEG attached
//! pictures, which the crates.io 0.5.7 release could not parse), fixes the
//! async entry point's type inference, runs the configured `ffprobe_bin` (we
//! keep the default binary), and sets `kill_on_drop` on the async child.
//! Callers keep the old outcomes: a failed run or parse is a failed probe —
//! an unknown duration ([`probe_duration`] returns
//! [`DurationError::Probe`]) and no attached picture
//! ([`probe_attached_pic`] returns `None`, so the thumbnail falls back to the
//! frame grab). No failure panics in this module or becomes a response
//! error.
//!
//! # Leniency
//!
//! The old parser was lenient field by field: a missing or non-numeric
//! `index`/`attached_pic` skipped that stream, a non-object `disposition`
//! counted as no picture, and one malformed stream never hid a later one.
//! easy-ffprobe deserializes the whole document in one step, so a single
//! malformed stream (or `format`) field fails the whole parse. That leniency
//! is gone by construction; what remains is the same outcome as before — an
//! unparsable document is a failed probe (unknown duration, no picture), not
//! an error the caller sees. ffprobe's own output is well-typed, but a field
//! it omits for a stream kind the crate requires still fails the document
//! (the reason for the fork's optional `level`); [`tests`] pins the
//! malformed-field behaviour.
//!
//! # Options and timeout
//!
//! Each read passes `-timeout` (the input's network I/O bound, equal to
//! [`PROBE_TIMEOUT`]), `-probesize`, `-analyzeduration`, and `-protocol_whitelist`
//! (the same bounds the old hand-built duration probe used). When this process
//! started the egress, it also passes `-http_proxy` pointing at it, so
//! ffprobe's HTTP(S) reads go through the same guard and policy as media
//! fetches. ffmpeg bypasses `-http_proxy` for loopback
//! destinations, so local test servers are read directly. The binary is the
//! default `ffprobe` (`ffprobe_bin` is never set). A timed-out read kills
//! ffprobe: the fork's async command sets `kill_on_drop(true)`, so dropping
//! the cancelled future terminates the child (`tests/ffprobe_timeout.rs` pins
//! it).

use std::time::Duration;

use easy_ffprobe::FfProbe;
use url::Url;

/// Process budget for one ffprobe read (spawn + container read + JSON parse).
/// Shared by the duration and attached-picture probes (both used 15 s).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Container bytes ffprobe may buffer before giving up (`-probesize`, the
/// value the old duration probe passed as `5M`).
const PROBE_SIZE_BYTES: u64 = 5 * 1024 * 1024;

/// Container analysis budget (`-analyzeduration`, the old `5000000` µs).
const ANALYZE_DURATION: Duration = Duration::from_secs(5);

/// Why a duration probe failed. `Blocked` fires before ffprobe spawns, in
/// the duration policy's SSRF gate; `Probe` covers every ffprobe failure
/// (spawn, exit status, timeout, unparsable output, no duration).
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

/// Container duration in seconds for the file at `target`, or why the probe
/// failed. `target` is passed to ffprobe as-is: the duration policy
/// ([`crate::duration`]) applies the SSRF gate and the sane-range check
/// around this call. Any failure is a plain error for the caller to swallow.
pub async fn probe_duration(target: &str) -> Result<f64, DurationError> {
    let info = run(target).await.map_err(DurationError::Probe)?;
    let duration = info
        .format
        .duration
        .ok_or_else(|| DurationError::Probe("ffprobe reported no duration".to_owned()))?;
    Ok(duration.as_secs_f64())
}

/// Absolute stream index of the first `attached_pic` video stream in the
/// file at `url`, if ffprobe reports one. `url` is already SSRF-checked.
/// Any failure (missing binary, timeout, exit status, unparsable output, no
/// picture) is `None`: the caller falls back to the frame grab.
pub async fn probe_attached_pic(url: &Url) -> Option<u32> {
    let info = run(url.as_str()).await.ok()?;
    attached_pic_index(&info)
}

/// Run ffprobe for `target` under [`PROBE_TIMEOUT`] and deserialize the
/// document. Every error is flattened to a message: callers treat a failed
/// probe as "unknown", never as a response error.
async fn run(target: &str) -> Result<FfProbe, String> {
    let config = probe_config(bakawatch_egress::endpoint::proxy_url());
    tokio::time::timeout(
        PROBE_TIMEOUT,
        easy_ffprobe::ffprobe_async_config(config, target),
    )
    .await
    .map_err(|_| "ffprobe timed out".to_owned())?
    .map_err(|e| format!("ffprobe failed: {e}"))
}

/// The probe's ffprobe options: the input's network timeout matches the
/// process budget, and `-http_proxy` routes plain-HTTP reads through the
/// egress when this process started one (`proxy` is `None` in tests, which
/// keeps them direct).
fn probe_config(proxy: Option<String>) -> easy_ffprobe::Config {
    // `httpproxy` is needed only when a proxy is set: ffmpeg opens HTTPS
    // through one with that internal protocol, and the whitelist refuses it
    // otherwise.
    let whitelist = match proxy {
        Some(_) => "http,https,tls,tcp,httpproxy",
        None => "http,https,tls,tcp",
    };
    let config = easy_ffprobe::Config::new()
        .timeout(PROBE_TIMEOUT)
        .probesize(PROBE_SIZE_BYTES)
        .analyzeduration(ANALYZE_DURATION)
        .protocol_whitelist(whitelist);
    match proxy {
        Some(proxy) => config.http_proxy(proxy),
        None => config,
    }
}

/// First stream flagged `attached_pic`, as a `u32` stream index (the
/// `-map 0:{index}` argument). An index that does not fit `u32` is skipped
/// like the old parser skipped it.
fn attached_pic_index(info: &FfProbe) -> Option<u32> {
    info.streams
        .iter()
        .find(|stream| stream.disposition.attached_pic == 1)
        .and_then(|stream| u32::try_from(stream.index).ok())
}

#[cfg(test)]
mod tests;
