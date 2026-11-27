//! Response headers for the media proxy.
//!
//! Header list: only this set is ever forwarded, so
//! upstream `set-cookie` and friends never leak to browsers. Every proxied
//! response carries `access-control-allow-origin: *` because `<track>`
//! subtitle fetches are CORS-gated.

use axum::http::{HeaderMap, HeaderValue};

/// Default browser `User-Agent` stamped on upstream fetches when the token
/// carries none. This fixed string keeps CDN/hotlink behavior consistent.
pub const DEFAULT_FETCH_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Upstream headers forwarded to the client (lowercase compare).
const PASSTHROUGH_HEADERS: &[&str] = &["content-length", "content-range", "etag", "last-modified"];

/// Case-insensitive header lookup over raw `(name, value)` pairs.
fn raw_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Build the proxied response headers for a fetched upstream body.
/// `range` is the client's `Range` header, if any: ranged responses must not
/// be cached, full ones are private for 60 s.
#[must_use]
pub fn passthrough_headers(upstream: &[(String, String)], range: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    insert_str(
        &mut headers,
        "content-type",
        raw_header(upstream, "content-type").unwrap_or("application/octet-stream"),
    );
    insert_str(
        &mut headers,
        "cache-control",
        match range {
            Some(_) => "private, no-store",
            None => "private, max-age=60, no-transform",
        },
    );
    insert_str(
        &mut headers,
        "accept-ranges",
        raw_header(upstream, "accept-ranges").unwrap_or("bytes"),
    );
    insert_str(&mut headers, "access-control-allow-origin", "*");
    for name in PASSTHROUGH_HEADERS {
        if let Some(value) = raw_header(upstream, name) {
            insert_str(&mut headers, name, value);
        }
    }
    headers
}

/// Headers for a directly served playlist body (synthetic paired-HLS master
/// or a HLS rewrite). Short cache: segments move, playlists change.
#[must_use]
pub fn playlist_headers(content_type: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    insert_str(&mut headers, "content-type", content_type);
    insert_str(
        &mut headers,
        "cache-control",
        if content_type.contains("mpegurl") {
            "private, max-age=5, no-transform"
        } else {
            "private, no-store, no-transform"
        },
    );
    insert_str(&mut headers, "access-control-allow-origin", "*");
    headers
}

/// Heuristic before buffering a body: is this likely an HLS playlist?
/// (URL suffix, mpegurl content type, or opaque CDN octet-stream without a
/// segment/media extension). The `#EXTM3U` body sniff stays in HLS rewrite with the
/// rewrite itself.
#[must_use]
pub fn hls_target_hint(target_url: &str, content_type: &str) -> bool {
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("mpegurl") || ct.contains("m3u8") {
        return true;
    }
    let path = target_url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if path.contains(".m3u8") {
        return true;
    }
    let opaque = ct.is_empty() || ct.contains("octet-stream") || ct.contains("text/plain");
    if !opaque {
        return false;
    }
    for ext in [".ts", ".m4s", ".mp4", ".webm", ".aac", ".m4a"] {
        if path.ends_with(ext) {
            return false;
        }
    }
    true
}

fn insert_str(headers: &mut HeaderMap, name: &str, value: &str) {
    if let (Ok(name), Ok(value)) = (
        name.parse::<axum::http::HeaderName>(),
        HeaderValue::from_str(value),
    ) {
        headers.insert(name, value);
    }
}
