//! ffprobe JSON parsing for the thumbnail cache: lenient typed output,
//! attached-picture index, and the `probe_attached_pic` spawn.
//!
//! Split from [`super`](super) to keep `mod.rs` under the 400-line cap.
//! Every field is lenient so malformed input degrades to `None` (the caller
//! falls back to the frame grab). [`super`](super) re-exports the two entry
//! points so existing paths keep working.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::{FFMPEG_IO_TIMEOUT_USEC, PROBE_TIMEOUT};

/// Typed ffprobe `-of json` output. Every field is lenient so malformed
/// input degrades to `None` (frame fallback), exactly like the previous
/// field-by-field read: a missing `streams` array is empty, a stream with
/// a missing or non-numeric `index`/`attached_pic` is skipped, and a
/// non-object `disposition` counts as no picture.
#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default, deserialize_with = "deserialize_streams_lenient")]
    streams: Vec<FfprobeStream>,
}

/// One `streams[]` entry: only `index` and `disposition.attached_pic`
/// matter; everything else ffprobe reports is ignored.
#[derive(Debug, Deserialize)]
struct FfprobeStream {
    #[serde(default, deserialize_with = "deserialize_optional_u64_lenient")]
    index: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_disposition_lenient")]
    disposition: FfprobeDisposition,
}

/// The `disposition` object: only `attached_pic` matters.
#[derive(Debug, Default, Deserialize)]
struct FfprobeDisposition {
    #[serde(default, deserialize_with = "deserialize_optional_u64_lenient")]
    attached_pic: Option<u64>,
}

/// `Some(n)` for JSON numbers that fit in `u64`, `None` for everything
/// else (including `null`/missing) — never an error, so one malformed
/// stream never poisons the whole output.
fn deserialize_optional_u64_lenient<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<Value>::deserialize(deserializer)?;
    Ok(raw.and_then(|v| v.as_u64()))
}

/// A non-object `disposition` (or `null`) counts as no picture instead of
/// failing the whole output; objects decode through the typed
/// [`FfprobeDisposition`], falling back to no picture when unparsable.
fn deserialize_disposition_lenient<'de, D>(deserializer: D) -> Result<FfprobeDisposition, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Value::deserialize(deserializer)?;
    if raw.is_object() {
        Ok(serde_json::from_value(raw).unwrap_or_default())
    } else {
        Ok(FfprobeDisposition::default())
    }
}

/// `streams` must be an array (anything else fails the whole output, like
/// the previous `as_array` read); entries that are not objects are skipped
/// so one malformed stream never hides a later attached picture.
fn deserialize_streams_lenient<'de, D>(deserializer: D) -> Result<Vec<FfprobeStream>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Value::deserialize(deserializer)?;
    match raw {
        Value::Array(items) => {
            let mut streams = Vec::with_capacity(items.len());
            for item in items {
                // Only objects are streams; serde structs also accept
                // sequences, so reject non-objects up front to keep the
                // previous skip-a-malformed-entry fallback.
                if !item.is_object() {
                    continue;
                }
                if let Ok(stream) = serde_json::from_value::<FfprobeStream>(item) {
                    streams.push(stream);
                }
            }
            Ok(streams)
        }
        _ => Err(serde::de::Error::custom("streams must be an array")),
    }
}

/// Absolute stream index of the first `attached_pic` video stream in an
/// ffprobe JSON document, if one is reported. Pure (no I/O) so malformed
/// documents are unit-testable; any failure is `None`.
pub(crate) fn attached_pic_index_from_ffprobe_json(bytes: &[u8]) -> Option<u32> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    // ffprobe emits an object; serde structs also accept sequences, so
    // reject non-objects up front to keep the previous fallback.
    if !value.is_object() {
        return None;
    }
    let output: FfprobeOutput = serde_json::from_value(value).ok()?;
    output.streams.into_iter().find_map(|stream| {
        if stream.disposition.attached_pic? != 1 {
            return None;
        }
        u32::try_from(stream.index?).ok()
    })
}

/// Absolute stream index of the first `attached_pic` video stream in the
/// file at `url`, if ffprobe reports one. `url` is already SSRF-checked.
/// Any failure (missing binary, timeout, unparsable output, no picture) is
/// `None`: the caller falls back to the frame grab.
pub(crate) async fn probe_attached_pic(url: &url::Url) -> Option<u32> {
    let child = tokio::process::Command::new("ffprobe")
        .args([
            "-hide_banner",
            "-v",
            "error",
            "-timeout",
            FFMPEG_IO_TIMEOUT_USEC,
            "-select_streams",
            "v",
            "-show_entries",
            "stream=index:stream_disposition",
            "-of",
            "json",
            url.as_str(),
        ])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let out = tokio::time::timeout(PROBE_TIMEOUT, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    attached_pic_index_from_ffprobe_json(&out.stdout)
}
