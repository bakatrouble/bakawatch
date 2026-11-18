//! Response headers for the media proxy (T20, PLAN §2.2).
//!
//! Header list mirrors the old `passthroughHeaders` / `playlistResponse`
//! (`src/server/media/http/proxy.ts`): only this set is ever forwarded, so
//! upstream `set-cookie` and friends never leak to browsers. Every proxied
//! response carries `access-control-allow-origin: *` because `<track>`
//! subtitle fetches are CORS-gated.

use axum::http::{HeaderMap, HeaderValue};

/// Default browser `User-Agent` stamped on upstream fetches when the token
/// carries none. Same string as the old `MEDIA_FETCH_UA` so CDN/hotlink
/// behavior stays consistent.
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
/// or a T21 rewrite). Short cache: segments move, playlists change.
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
/// Port of the old `playlistTargetHint` (URL suffix, mpegurl content type,
/// or opaque CDN octet-stream without a segment/media extension). The
/// `#EXTM3U` body sniff from `shouldAttemptPlaylistRewrite` stays in T21
/// with the rewrite itself.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn upstream() -> Vec<(String, String)> {
        vec![
            ("Content-Type".to_owned(), "video/mp4".to_owned()),
            ("Content-Length".to_owned(), "1234".to_owned()),
            ("ETag".to_owned(), "\"abc\"".to_owned()),
            (
                "Last-Modified".to_owned(),
                "Tue, 01 Jan 2025 00:00:00 GMT".to_owned(),
            ),
            ("Set-Cookie".to_owned(), "sess=1".to_owned()),
        ]
    }

    #[test]
    fn passthrough_forwards_only_the_allowlisted_headers() {
        let headers = passthrough_headers(&upstream(), None);
        assert_eq!(headers["content-type"], "video/mp4");
        assert_eq!(headers["content-length"], "1234");
        assert_eq!(headers["etag"], "\"abc\"");
        assert_eq!(headers["last-modified"], "Tue, 01 Jan 2025 00:00:00 GMT");
        assert_eq!(headers["access-control-allow-origin"], "*");
        assert_eq!(
            headers["cache-control"],
            "private, max-age=60, no-transform"
        );
        assert_eq!(headers["accept-ranges"], "bytes");
        assert!(!headers.contains_key("set-cookie"));
    }

    #[test]
    fn passthrough_defaults_and_ranged_cache_control() {
        let headers = passthrough_headers(&[], Some("bytes=0-99"));
        assert_eq!(headers["content-type"], "application/octet-stream");
        assert_eq!(headers["accept-ranges"], "bytes");
        assert_eq!(headers["cache-control"], "private, no-store");
    }

    #[test]
    fn playlist_headers_use_short_cache() {
        let headers = playlist_headers("application/vnd.apple.mpegurl; charset=utf-8");
        assert_eq!(headers["cache-control"], "private, max-age=5, no-transform");
        assert_eq!(headers["access-control-allow-origin"], "*");
        let other = playlist_headers("application/octet-stream");
        assert_eq!(other["cache-control"], "private, no-store, no-transform");
    }

    #[test]
    fn hls_hint_matches_old_playlist_target_hint() {
        assert!(hls_target_hint("https://cdn.example/live.m3u8", ""));
        assert!(hls_target_hint(
            "https://cdn.example/seg",
            "application/vnd.apple.mpegurl"
        ));
        assert!(hls_target_hint(
            "https://cdn.example/seg",
            "application/octet-stream"
        ));
        // "octet-streamx" still contains "octet-stream": opaque, like the
        // old `includes` check, so a bare segment name is a hint ...
        assert!(hls_target_hint(
            "https://cdn.example/seg",
            "application/octet-streamx"
        ));
        // ... unless the URL carries a segment/media extension.
        assert!(!hls_target_hint(
            "https://cdn.example/seg.mp4",
            "application/octet-streamx"
        ));
        assert!(!hls_target_hint(
            "https://cdn.example/seg.ts",
            "application/octet-stream"
        ));
        assert!(!hls_target_hint("https://cdn.example/v.mp4", "video/mp4"));
    }
}
