//! Server-side thumbnails for non-YouTube video URLs (SYNC-147).
//!
//! Playlist items from progressive video URLs (for example the Big Buck
//! Bunny mp4) get no client-side thumbnail, so the server builds one JPEG
//! into a disk cache and serves it from `GET /api/thumbnails/{key}`.
//!
//! Source order: embedded cover art first (an `attached_pic` video stream
//! detected with ffprobe, extracted with ffmpeg), otherwise one grabbed
//! frame at [`offset_secs`]. The fetch URL is always the item's **playable
//! URL**, and only when it is a direct upstream `http(s)` URL (the native
//! direct-file path). Relay items carry a same-origin
//! `/api/media/proxy/{token}` playable URL — ffmpeg/ffprobe are never
//! pointed at those; YouTube/Vimeo relay brands already have client-side
//! thumbnails from the video id. Before anything spawns, the fetch URL
//! passes the same SSRF gate as the media proxy
//! ([`assert_public_http_url_resolved_with_allowlist`]): a blocked or
//! private address aborts the generation, and nothing is spawned.
//!
//! The cache is keyed by `sha256(source_url)` hex ([`thumbnail_key`]): keys
//! never contain the source URL, and the key, route, and wire payload are
//! identical whichever source produced the image ([`ThumbnailSource`] is
//! logs/tests only). Work is bounded: at most one concurrent generation per
//! item (an in-process single-flight set), a per-step process timeout, a
//! 320 px wide image, and any failure is a no-op (no thumbnail, no error on
//! the item). A broken attached picture falls back to the frame grab rather
//! than failing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::media::proxy::token::url_sha256_hex;
use crate::media::url_safety::AllowList;
use crate::media::url_safety::{assert_public_http_url_resolved_with_allowlist, dns::DnsLookup};

/// Width of the generated thumbnail image in px (height follows aspect).
pub const THUMBNAIL_WIDTH: u32 = 320;
/// Per-step ffmpeg budget, including process spawn and the image build.
pub const GENERATION_TIMEOUT: Duration = Duration::from_secs(25);
/// ffprobe cover-detection budget (container metadata only, no decode).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
/// ffmpeg HTTP I/O timeout, in microseconds (`-timeout` takes µs).
const FFMPEG_IO_TIMEOUT_USEC: &str = "10000000";
/// Cache-Control for served thumbnails: keys are content-addressed.
pub const THUMBNAIL_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// Cache key for an item: lowercase hex `SHA-256(source_url)`. The key
/// never contains the source URL itself.
#[must_use]
pub fn thumbnail_key(source_url: &str) -> String {
    url_sha256_hex(source_url)
}

/// Same-origin URL served for a cache `key`.
#[must_use]
pub fn thumbnail_url(key: &str) -> String {
    format!("/api/thumbnails/{key}")
}

/// True for the 64 lowercase hex chars [`thumbnail_key`] produces. The
/// route rejects anything else, so keys can never escape the cache dir.
#[must_use]
pub fn is_valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Frame offset in seconds: 10% of a known duration (clamped to 1–10 s),
/// else 1 s into the file.
#[must_use]
pub fn offset_secs(duration_secs: Option<f64>) -> f64 {
    match duration_secs {
        Some(d) if d.is_finite() && d * 0.1 > 1.0 => (d * 0.1).min(10.0),
        _ => 1.0,
    }
}

/// Disk cache directory: `THUMBNAIL_CACHE_DIR` when set, else a
/// `bakasync-thumbnails` directory in the OS temp dir.
#[must_use]
pub fn cache_dir() -> PathBuf {
    std::env::var("THUMBNAIL_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("bakasync-thumbnails"))
}

/// True when the `ffmpeg` binary runs (checked once per call; generation
/// treats a missing binary as a plain failure, a no-op on the item).
#[must_use]
pub fn ffmpeg_available() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Why a thumbnail build failed. `Blocked` fires before ffprobe/ffmpeg
/// spawn, so the SSRF gate rejects private addresses without running
/// anything.
#[derive(Debug, PartialEq, Eq)]
pub enum GenerateError {
    /// The fetch URL failed the SSRF gate.
    Blocked(String),
    /// ffprobe/ffmpeg failed, timed out, or produced no JPEG.
    Ffmpeg(String),
}

/// Which embedded image produced a cached thumbnail: cover art from the
/// file's metadata, or a grabbed video frame. Logs and tests only — the
/// cache key, route, and wire payload are identical either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbnailSource {
    /// An `attached_pic` stream extracted from the file's metadata.
    CoverArt,
    /// One decoded video frame at [`offset_secs`].
    Frame,
}

/// Disk cache plus the per-item single-flight guard. Clone shares the
/// in-flight set; [`ThumbnailCache::shared`] is the process-wide instance
/// the route and the generator agree on.
#[derive(Clone, Debug, Default)]
pub struct ThumbnailCache {
    dir: PathBuf,
    inflight: Arc<Mutex<HashSet<String>>>,
}

/// Held while one item generates; dropping it releases the single-flight
/// slot so a later request may try again.
#[derive(Debug)]
pub struct GenerationGuard {
    cache: ThumbnailCache,
    key: String,
}

impl Drop for GenerationGuard {
    fn drop(&mut self) {
        self.cache.release(&self.key);
    }
}

impl ThumbnailCache {
    /// Cache over `dir` with an empty in-flight set.
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            inflight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Process-wide cache over [`cache_dir`].
    pub fn shared() -> &'static Self {
        static SHARED: LazyLock<ThumbnailCache> =
            LazyLock::new(|| ThumbnailCache::new(cache_dir()));
        &SHARED
    }

    /// Cache directory this instance serves from.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Filesystem path for `key`, or `None` when the key is malformed
    /// (never a path outside the cache dir: only `[0-9a-f]{64}` passes).
    #[must_use]
    pub fn path_for_key(&self, key: &str) -> Option<PathBuf> {
        if !is_valid_key(key) {
            return None;
        }
        Some(self.dir.join(format!("{key}.jpg")))
    }

    /// Path for `key` when the JPEG is already cached, else `None`
    /// (malformed keys and cache misses both miss: the route 404s).
    #[must_use]
    pub fn cached_path(&self, key: &str) -> Option<PathBuf> {
        let path = self.path_for_key(key)?;
        path.is_file().then_some(path)
    }

    /// Claim the generation slot for `key`. `None` means a generation is
    /// already running: the caller must not start a second one.
    #[must_use]
    pub fn try_acquire(&self, key: &str) -> Option<GenerationGuard> {
        let mut inflight = self.inflight.lock().expect("inflight mutex");
        if !inflight.insert(key.to_owned()) {
            return None;
        }
        Some(GenerationGuard {
            cache: self.clone(),
            key: key.to_owned(),
        })
    }

    /// Release the slot (also runs on [`GenerationGuard`] drop).
    pub fn release(&self, key: &str) {
        self.inflight.lock().expect("inflight mutex").remove(key);
    }
}

/// Build the cached JPEG for `fetch_url` into `out`: embedded cover art
/// first (an `attached_pic` video stream detected with ffprobe, extracted
/// with ffmpeg), otherwise one frame at [`offset_secs`]. The URL passes the
/// SSRF gate first (same check as the media proxy); ffmpeg/ffprobe read the
/// checked URL directly, each with its own I/O timeout on top of the
/// per-step process budgets. Returns which source produced the image
/// (logs/tests only, never the wire). Any failure is a plain error for the
/// caller to swallow: generation failure is a no-op on the item.
pub async fn generate_thumbnail(
    fetch_url: &str,
    duration_secs: Option<f64>,
    out: &Path,
    allow: &AllowList,
    dns: &(dyn DnsLookup + Send + Sync),
) -> Result<ThumbnailSource, GenerateError> {
    let checked = assert_public_http_url_resolved_with_allowlist(fetch_url, dns, allow)
        .map_err(|e| GenerateError::Blocked(e.to_string()))?;
    if let Some(parent) = out.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| GenerateError::Ffmpeg(format!("cache dir unreachable: {e}")))?;
    }
    // Stage through a sibling temp file that keeps a `.jpg` suffix so
    // ffmpeg still infers the image muxer, then publish with a rename.
    let tmp = out.with_extension("part.jpg");
    let scale = format!("scale={THUMBNAIL_WIDTH}:-1");
    if let Some(index) = probe_attached_pic(&checked).await {
        let map = format!("0:{index}");
        if ffmpeg_to_jpeg(
            &[
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-timeout",
                FFMPEG_IO_TIMEOUT_USEC,
                "-i",
                checked.as_str(),
                "-map",
                &map,
                "-frames:v",
                "1",
                "-vf",
                &scale,
                "-q:v",
                "4",
                &tmp.to_string_lossy(),
            ],
            &tmp,
        )
        .await
        .is_ok()
        {
            publish(&tmp, out).await?;
            return Ok(ThumbnailSource::CoverArt);
        }
        // A broken attached picture falls back to the frame grab below
        // rather than leaving the item without a thumbnail.
    }
    let offset = offset_secs(duration_secs).to_string();
    // `0:V` selects real video streams only, so a detected-but-broken
    // attached picture can never shadow the frame fallback.
    ffmpeg_to_jpeg(
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-y",
            "-ss",
            &offset,
            "-timeout",
            FFMPEG_IO_TIMEOUT_USEC,
            "-i",
            checked.as_str(),
            "-map",
            "0:V",
            "-frames:v",
            "1",
            "-vf",
            &scale,
            "-q:v",
            "4",
            &tmp.to_string_lossy(),
        ],
        &tmp,
    )
    .await?;
    publish(&tmp, out).await?;
    Ok(ThumbnailSource::Frame)
}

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
fn attached_pic_index_from_ffprobe_json(bytes: &[u8]) -> Option<u32> {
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

/// Run ffmpeg with `args`, expecting a single JPEG at `tmp`. Validates the
/// SOI marker and removes `tmp` on failure; any failure (spawn, timeout,
/// exit status, non-JPEG) is a [`GenerateError`].
async fn ffmpeg_to_jpeg(args: &[&str], tmp: &Path) -> Result<(), GenerateError> {
    let mut child = tokio::process::Command::new("ffmpeg")
        .args(args)
        .spawn()
        .map_err(|e| GenerateError::Ffmpeg(format!("ffmpeg unavailable: {e}")))?;
    let status = tokio::time::timeout(GENERATION_TIMEOUT, child.wait())
        .await
        .map_err(|_| {
            let _ = child.start_kill();
            GenerateError::Ffmpeg("ffmpeg timed out".to_owned())
        })?
        .map_err(|e| GenerateError::Ffmpeg(format!("ffmpeg wait failed: {e}")))?;
    if !status.success() {
        let _ = tokio::fs::remove_file(tmp).await;
        return Err(GenerateError::Ffmpeg(format!(
            "ffmpeg exited with {status}"
        )));
    }
    let bytes = tokio::fs::read(tmp)
        .await
        .map_err(|e| GenerateError::Ffmpeg(format!("image unreadable: {e}")))?;
    if bytes.len() < 2 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        let _ = tokio::fs::remove_file(tmp).await;
        return Err(GenerateError::Ffmpeg("ffmpeg produced no JPEG".to_owned()));
    }
    Ok(())
}

/// Publish a validated staged image into the cache.
async fn publish(tmp: &Path, out: &Path) -> Result<(), GenerateError> {
    tokio::fs::rename(tmp, out)
        .await
        .map_err(|e| GenerateError::Ffmpeg(format!("cache publish failed: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests;
