use bakawatch_media::proxy::headers::*;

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
fn hls_hint_targets() {
    assert!(hls_target_hint("https://cdn.example/live.m3u8", ""));
    assert!(hls_target_hint(
        "https://cdn.example/seg",
        "application/vnd.apple.mpegurl"
    ));
    assert!(hls_target_hint(
        "https://cdn.example/seg",
        "application/octet-stream"
    ));
    // "octet-streamx" still contains "octet-stream": opaque (substring
    // match), so a bare segment name is a hint ...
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
