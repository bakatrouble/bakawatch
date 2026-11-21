//! Server thumbnail cache-key helpers (SYNC-147).
//!
//! Moved from `bakasync::media::thumbnail` (SYNC-204 step 3): pure key/URL/
//! offset helpers with no fs, process, or network dependency. Generation
//! (`generate_thumbnail`), the disk cache ([`ThumbnailCache`](TODO)), and
//! the route stay in the monolith. The monolith re-exports these items from
//! `media::thumbnail::*`.

use crate::tokens::url_sha256_hex;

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
