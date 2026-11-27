//! Every ffmpeg child process in the crate: the argument lists for a single
//! JPEG frame or cover-art extraction, and the spawn that runs one.
//!
//! The spawn runs the `ffmpeg` binary from `PATH`, with the egress proxy as
//! `-http_proxy` when this process started the egress (ffmpeg applies input
//! options to the next `-i`, so the proxy goes first). Each run has an I/O
//! timeout passed to ffmpeg and a process budget on our side; a run that
//! exits without a JPEG is a failure, and its staged file is removed.
//! Errors are plain strings: the thumbnail module wraps them in its own
//! error type, and callers swallow them (a failed thumbnail is a no-op).

use std::path::Path;
use std::time::Duration;

/// Per-run ffmpeg budget, including process spawn and the image build.
pub const GENERATION_TIMEOUT: Duration = Duration::from_secs(25);
/// ffmpeg HTTP I/O timeout, in microseconds (`-timeout` takes µs).
const IO_TIMEOUT_USEC: &str = "10000000";

/// Arguments that extract one embedded cover-art picture (video stream
/// `index` of `input`), scaled with `scale`, written to `out` as JPEG.
#[must_use]
pub fn cover_art_args(input: &str, index: u32, scale: &str, out: &str) -> Vec<String> {
    let map = format!("0:{index}");
    jpeg_args(&[], input, &["-map", &map, "-frames:v", "1"], scale, out)
}

/// Arguments that grab one frame of `input` at `offset` (seconds, as ffmpeg
/// reads it), scaled with `scale`, written to `out` as JPEG. Only real video
/// streams are considered (`0:V`), so a broken attached picture cannot shadow
/// the grab.
#[must_use]
pub fn frame_args(input: &str, offset: &str, scale: &str, out: &str) -> Vec<String> {
    jpeg_args(
        &["-ss", offset],
        input,
        &["-map", "0:V", "-frames:v", "1"],
        scale,
        out,
    )
}

/// One single-frame JPEG command: the fixed flags, `seek` (before the input,
/// so it seeks), the I/O timeout, the input, the stream selection, then the
/// scale filter and JPEG quality.
fn jpeg_args(
    seek: &[&str],
    input: &str,
    selection: &[&str],
    scale: &str,
    out: &str,
) -> Vec<String> {
    let fixed = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y"];
    let mut args: Vec<&str> = fixed.to_vec();
    args.extend_from_slice(seek);
    args.extend_from_slice(&["-timeout", IO_TIMEOUT_USEC, "-i", input]);
    args.extend_from_slice(selection);
    args.extend_from_slice(&["-vf", scale, "-q:v", "4", out]);
    args.into_iter().map(str::to_owned).collect()
}

/// Run ffmpeg with `args`, expecting a single JPEG at `tmp`. Validates the
/// SOI marker and removes `tmp` on failure. Returns the failure as text.
///
/// # Errors
/// The spawn, the wait, a timeout, a non-zero exit, an unreadable file, or
/// output that is not a JPEG.
pub async fn run_to_jpeg(args: &[String], tmp: &Path) -> Result<(), String> {
    let mut command = tokio::process::Command::new("ffmpeg");
    if let Some(proxy) = bakawatch_egress::endpoint::proxy_url() {
        command.args(["-http_proxy", proxy.as_str()]);
    }
    let mut child = command
        .args(args)
        .spawn()
        .map_err(|e| format!("ffmpeg unavailable: {e}"))?;
    let status = tokio::time::timeout(GENERATION_TIMEOUT, child.wait())
        .await
        .map_err(|_| {
            let _ = child.start_kill();
            "ffmpeg timed out".to_owned()
        })?
        .map_err(|e| format!("ffmpeg wait failed: {e}"))?;
    if !status.success() {
        let _ = tokio::fs::remove_file(tmp).await;
        return Err(format!("ffmpeg exited with {status}"));
    }
    let bytes = tokio::fs::read(tmp)
        .await
        .map_err(|e| format!("image unreadable: {e}"))?;
    if bytes.len() < 2 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        let _ = tokio::fs::remove_file(tmp).await;
        return Err("ffmpeg produced no JPEG".to_owned());
    }
    Ok(())
}
