//! Subtitle fonts served from a static, cacheable path.
//!
//! The resolver copies the fonts a styled (ASS/SSA) track names into a disk
//! cache keyed by `sha256(upstream URL)`. The API serves a cached font at
//! `/api/fonts/{key}` with a long immutable cache header, so no per-room
//! token is needed and browsers keep the file. Keys never contain the
//! upstream URL (which carries the server key).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use sha2::{Digest, Sha256};

/// Cache-Control for served fonts: keys are content-addressed.
pub const FONT_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// Disk cache directory: `FONT_CACHE_DIR` when set, else a `bakawatch-fonts`
/// directory in the OS temp dir.
#[must_use]
pub fn cache_dir() -> PathBuf {
    std::env::var("FONT_CACHE_DIR").map_or_else(
        |_| std::env::temp_dir().join("bakawatch-fonts"),
        PathBuf::from,
    )
}

/// Cache key for one upstream font: lowercase hex `SHA-256(upstream_url)`.
#[must_use]
pub fn font_key(upstream_url: &str) -> String {
    let digest = Sha256::digest(upstream_url.as_bytes());
    digest
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            // Writing to a String cannot fail.
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Same-origin URL served for a cache `key`.
#[must_use]
pub fn font_url(key: &str) -> String {
    format!("/api/fonts/{key}")
}

/// Only `[0-9a-f]{64}` is a valid key, so a key never names a path outside
/// the cache directory.
#[must_use]
pub fn is_valid_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Disk cache of subtitle fonts. Clone is cheap: it holds only the directory.
#[derive(Clone, Debug)]
pub struct FontCache {
    dir: PathBuf,
}

impl FontCache {
    /// Cache over `dir`.
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Process-wide cache over [`cache_dir`].
    #[must_use]
    pub fn shared() -> &'static Self {
        static SHARED: LazyLock<FontCache> = LazyLock::new(|| FontCache::new(cache_dir()));
        &SHARED
    }

    /// Filesystem path for `key`, or `None` for a malformed key.
    #[must_use]
    pub fn path_for_key(&self, key: &str) -> Option<PathBuf> {
        is_valid_key(key).then(|| self.dir.join(format!("{key}.font")))
    }

    /// The cached font bytes for `key`, or `None` when not cached.
    pub async fn read_cached(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.path_for_key(key)?;
        tokio::fs::read(path).await.ok()
    }

    /// Store `bytes` as the font for `upstream_url` and return its key.
    /// Writes only when absent (a key is content-addressed by its URL).
    ///
    /// # Errors
    ///
    /// The directory or file cannot be written.
    pub async fn store(&self, upstream_url: &str, bytes: &[u8]) -> std::io::Result<String> {
        let key = font_key(upstream_url);
        let Some(path) = self.path_for_key(&key) else {
            return Err(std::io::Error::other("font key"));
        };
        if !path.is_file() {
            tokio::fs::create_dir_all(&self.dir).await?;
            let tmp = path.with_extension("tmp");
            tokio::fs::write(&tmp, bytes).await?;
            tokio::fs::rename(&tmp, &path).await?;
        }
        Ok(key)
    }

    /// The cache directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// MIME type of a font by its leading bytes: WOFF2, WOFF, OpenType or
/// TrueType (the default).
#[must_use]
pub fn font_mime(bytes: &[u8]) -> &'static str {
    match bytes.get(0..4) {
        Some(b"wOF2") => "font/woff2",
        Some(b"wOFF") => "font/woff",
        Some(b"OTTO") => "font/otf",
        _ => "font/ttf",
    }
}
