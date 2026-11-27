//! Binary probes for the media unit tests. The fixture tests call these to
//! decide between running and a loud skip, so a missing binary is reported
//! instead of passing silently.

/// True when the `ffprobe` binary runs (checked once per call).
#[must_use]
pub fn ffprobe_available() -> bool {
    std::process::Command::new("ffprobe")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// True when the `ffmpeg` binary runs (checked once per call).
#[must_use]
pub fn ffmpeg_available() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}
