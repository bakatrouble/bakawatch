//! Server-side thumbnails for non-YouTube video URLs.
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

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::{DnsLookup, assert_public_http_url_resolved_with_allowlist};
use bakawatch_store::repos::tokens::url_sha256_hex;

use crate::ffmpeg;
use crate::ffprobe::probe_attached_pic;

/// Width of the generated thumbnail image in px (height follows aspect).
pub const THUMBNAIL_WIDTH: u32 = 320;
/// Cache-Control for served thumbnails: keys are content-addressed.
pub const THUMBNAIL_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// Disk cache directory: `THUMBNAIL_CACHE_DIR` when set, else a
/// `bakawatch-thumbnails` directory in the OS temp dir.
#[must_use]
pub fn cache_dir() -> PathBuf {
    std::env::var("THUMBNAIL_CACHE_DIR").map_or_else(
        |_| std::env::temp_dir().join("bakawatch-thumbnails"),
        PathBuf::from,
    )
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
    #[must_use]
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

    /// The cached JPEG bytes for `key`, or `None` when it is not cached or
    /// unreadable.
    pub async fn read_cached(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.cached_path(key)?;
        tokio::fs::read(&path).await.ok()
    }

    /// Claim the generation slot for `key`. `None` means a generation is
    /// already running: the caller must not start a second one.
    #[must_use]
    pub fn try_acquire(&self, key: &str) -> Option<GenerationGuard> {
        let mut inflight = self
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        self.inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key);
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
        let args = ffmpeg::cover_art_args(checked.as_str(), index, &scale, &tmp.to_string_lossy());
        if ffmpeg::run_to_jpeg(&args, &tmp).await.is_ok() {
            publish(&tmp, out).await?;
            return Ok(ThumbnailSource::CoverArt);
        }
        // A broken attached picture falls back to the frame grab below
        // rather than leaving the item without a thumbnail.
    }
    let offset = offset_secs(duration_secs).to_string();
    let args = ffmpeg::frame_args(checked.as_str(), &offset, &scale, &tmp.to_string_lossy());
    ffmpeg::run_to_jpeg(&args, &tmp)
        .await
        .map_err(GenerateError::Ffmpeg)?;
    publish(&tmp, out).await?;
    Ok(ThumbnailSource::Frame)
}

/// Publish a validated staged image into the cache.
async fn publish(tmp: &Path, out: &Path) -> Result<(), GenerateError> {
    tokio::fs::rename(tmp, out)
        .await
        .map_err(|e| GenerateError::Ffmpeg(format!("cache publish failed: {e}")))?;
    Ok(())
}

// Cache-key helpers: pure key, URL and offset functions with no fs, process
// or network dependency.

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
