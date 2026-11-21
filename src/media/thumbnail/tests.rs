//! Unit + integration coverage for the thumbnail image cache (SYNC-147).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    GenerateError, ThumbnailCache, ThumbnailSource, attached_pic_index_from_ffprobe_json,
    cache_dir, ffmpeg_available, generate_thumbnail, is_valid_key, offset_secs, probe_attached_pic,
    thumbnail_key, thumbnail_url,
};
use crate::media::proxy::SystemDns;
use crate::media::url_safety::AllowList;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// Unique scratch dir per test (parallel-safe within one process).
fn scratch_dir(name: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!(
        "bakasync-thumb-{name}-{}-{seq}",
        std::process::id()
    ))
}

/// False (with a loud skip, not a silent pass) when ffmpeg is unavailable.
async fn require_ffmpeg() -> bool {
    if !ffmpeg_available() {
        eprintln!("SKIP thumbnail fixture test: ffmpeg not on PATH");
        return false;
    }
    true
}

/// Run ffmpeg, asserting success.
async fn run_ffmpeg(args: &[&str]) {
    let status = tokio::process::Command::new("ffmpeg")
        .args(args)
        .status()
        .await
        .expect("ffmpeg spawns");
    assert!(status.success(), "ffmpeg failed: {status} ({args:?})");
}

/// `127.0.0.1` allowlist entry for the loopback fixture servers.
fn loopback_allow() -> AllowList {
    AllowList::from_entries(&["127.0.0.1".to_owned()]).expect("loopback allowlist parses")
}

/// Serve `(route, bytes)` pairs over HTTP on loopback; returns the base URL.
async fn serve_files(files: Vec<(String, Vec<u8>)>) -> String {
    let mut app = axum::Router::new();
    for (route, bytes) in files {
        app = app.route(
            &route,
            axum::routing::get(move || {
                let bytes = bytes.clone();
                async move { ([(axum::http::header::CONTENT_TYPE, "video/mp4")], bytes) }
            }),
        );
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fixture listener");
    let addr = listener.local_addr().expect("fixture addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("fixture serves");
    });
    format!("http://{addr}")
}

/// Average R/G/B of an image via ffmpeg rawvideo decode.
async fn average_rgb(image: &Path) -> (f64, f64, f64) {
    let out = tokio::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-i",
            image.to_str().expect("utf8 image path"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .await
        .expect("thumbnail decode spawns");
    assert!(out.status.success(), "thumbnail decodes");
    let px = &out.stdout;
    assert!(!px.is_empty() && px.len() % 3 == 0, "raw rgb pixels");
    let (mut r, mut g, mut b) = (0u64, 0u64, 0u64);
    for c in px.as_chunks::<3>().0 {
        r += u64::from(c[0]);
        g += u64::from(c[1]);
        b += u64::from(c[2]);
    }
    let n = (px.len() / 3) as f64;
    (r as f64 / n, g as f64 / n, b as f64 / n)
}

/// Render a 3 s testsrc mp4 at `dir/video.mp4`; returns its UTF-8 path.
async fn render_video(dir: &Path) -> String {
    let video = dir.join("video.mp4");
    run_ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x240:rate=10:duration=3",
        "-pix_fmt",
        "yuv420p",
        video.to_str().expect("utf8 video path"),
    ])
    .await;
    video.to_str().expect("utf8 video path").to_owned()
}

/// Render a solid-red 640x480 PNG cover at `dir/cover.png`; returns its
/// UTF-8 path.
async fn render_red_cover(dir: &Path) -> String {
    let cover = dir.join("cover.png");
    run_ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "color=size=640x480:color=red",
        "-frames:v",
        "1",
        cover.to_str().expect("utf8 cover path"),
    ])
    .await;
    cover.to_str().expect("utf8 cover path").to_owned()
}

/// Attached-picture stream index for a served URL, if ffprobe sees one.
async fn detected_pic(url: &str) -> Option<u32> {
    probe_attached_pic(&url::Url::parse(url).expect("fixture url")).await
}

/// Mux `cover` onto `video` as an `attached_pic` stream; returns the path.
async fn mux_cover(dir: &Path, name: &str, video: &str, cover: &str) -> String {
    let muxed = dir.join(name);
    run_ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-i",
        video,
        "-i",
        cover,
        "-map",
        "0",
        "-map",
        "1",
        "-c",
        "copy",
        "-disposition:v:1",
        "attached_pic",
        muxed.to_str().expect("utf8 muxed path"),
    ])
    .await;
    muxed.to_str().expect("utf8 muxed path").to_owned()
}

fn assert_jpeg(bytes: &[u8]) {
    assert!(bytes.len() > 100, "image is not trivially small");
    assert_eq!(
        &bytes[..2],
        &[0xFF, 0xD8],
        "cached image is a JPEG (SOI marker)"
    );
}

#[test]
fn key_is_opaque_and_stable() {
    let url = "https://test-videos.co.uk/vids/bigbuckbunny/mp4/h264/1080/Big_Buck_Bunny_1080_10s_30MB.mp4";
    let key = thumbnail_key(url);
    assert_eq!(key.len(), 64, "sha256 hex key");
    assert!(is_valid_key(&key));
    // The key must not expose the source URL.
    assert!(!key.contains("http"), "key leaks the scheme: {key}");
    assert!(!key.contains("test-videos"), "key leaks the host: {key}");
    assert_eq!(key, thumbnail_key(url), "key derivation is stable");
    assert_ne!(
        key,
        thumbnail_key("https://cdn.example/other.mp4"),
        "distinct urls hash distinctly"
    );
}

#[test]
fn thumbnail_url_routes_to_the_cache() {
    let key = thumbnail_key("https://cdn.example/v.mp4");
    assert_eq!(thumbnail_url(&key), format!("/api/thumbnails/{key}"));
}

#[test]
fn invalid_keys_never_map_into_the_cache() {
    let cache = ThumbnailCache::new(scratch_dir("keys"));
    for bad in [
        "",
        "not-hex",
        "a".repeat(63).as_str(),
        "g".repeat(64).as_str(),
        "../escape",
        "a/b/c",
    ] {
        assert!(!is_valid_key(bad), "must reject {bad:?}");
        assert!(cache.path_for_key(bad).is_none(), "no path for {bad:?}");
        assert!(cache.cached_path(bad).is_none(), "no cache hit for {bad:?}");
    }
    // Well-formed but uncached keys miss too: the route 404s.
    let missing = thumbnail_key("https://cdn.example/never-generated.mp4");
    assert!(cache.cached_path(&missing).is_none());
}

#[test]
fn second_acquire_while_generating_returns_none() {
    let cache = ThumbnailCache::new(scratch_dir("singleflight"));
    let key = thumbnail_key("https://cdn.example/v.mp4");
    let first = cache.try_acquire(&key);
    assert!(first.is_some(), "first generation starts");
    assert!(
        cache.try_acquire(&key).is_none(),
        "a second request for the same item must not start a second generation"
    );
    drop(first);
    assert!(
        cache.try_acquire(&key).is_some(),
        "releasing the guard frees the slot"
    );
}

#[test]
fn default_cache_dir_is_scoped_temp() {
    // Env override unset in CI; only assert the fallback shape here.
    if std::env::var("THUMBNAIL_CACHE_DIR").is_err() {
        assert!(
            cache_dir().ends_with("bakasync-thumbnails"),
            "unexpected default {:?}",
            cache_dir()
        );
    }
}

#[test]
fn offset_prefers_ten_percent_with_a_one_second_floor() {
    assert_eq!(offset_secs(None), 1.0);
    assert_eq!(offset_secs(Some(10.0)), 1.0);
    assert_eq!(offset_secs(Some(5.0)), 1.0);
    assert_eq!(offset_secs(Some(60.0)), 6.0);
    assert_eq!(offset_secs(Some(600.0)), 10.0, "clamped to 10 s");
    assert_eq!(offset_secs(Some(f64::NAN)), 1.0);
}

#[tokio::test]
async fn ssrf_gate_rejects_loopback_before_anything_runs() {
    let cache = ThumbnailCache::new(scratch_dir("ssrf"));
    let key = thumbnail_key("http://127.0.0.1:9/private.mp4");
    let out = cache.path_for_key(&key).expect("valid key maps to a path");
    let err = generate_thumbnail(
        "http://127.0.0.1:9/private.mp4",
        None,
        &out,
        &AllowList::empty(),
        &SystemDns,
    )
    .await
    .expect_err("loopback must be blocked");
    assert!(
        matches!(err, GenerateError::Blocked(_)),
        "expected the SSRF block before any ffprobe/ffmpeg spawn, got {err:?}"
    );
    assert!(!out.exists(), "blocked URLs leave no cache file");
}

/// End-to-end frame grab from a local fixture over HTTP: no cover art, so
/// the offset frame is used. Needs the `ffmpeg` binary; otherwise it
/// reports the skip instead of passing silently.
#[tokio::test]
async fn falls_back_to_the_frame_without_cover_art() {
    if !require_ffmpeg().await {
        return;
    }
    let dir = scratch_dir("frame");
    tokio::fs::create_dir_all(&dir).await.expect("scratch dir");
    let video = render_video(&dir).await;
    let bytes = tokio::fs::read(&video).await.expect("fixture bytes");
    let base = serve_files(vec![("/video.mp4".to_owned(), bytes)]).await;
    let url = format!("{base}/video.mp4");
    assert!(
        detected_pic(&url).await.is_none(),
        "plain fixture has no attached picture"
    );
    let out = dir.join("thumb.jpg");
    let source = generate_thumbnail(&url, Some(3.0), &out, &loopback_allow(), &SystemDns)
        .await
        .expect("frame generation from the served fixture");
    assert_eq!(source, ThumbnailSource::Frame);
    assert_jpeg(&tokio::fs::read(&out).await.expect("cached frame"));
}

/// A fixture with an attached picture uses the cover art, not the frame:
/// the video is testsrc bars while the cover is solid red, so a red
/// thumbnail proves the cover won.
#[tokio::test]
async fn prefers_embedded_cover_art_over_the_frame() {
    if !require_ffmpeg().await {
        return;
    }
    let dir = scratch_dir("cover");
    tokio::fs::create_dir_all(&dir).await.expect("scratch dir");
    let video = render_video(&dir).await;
    let cover = render_red_cover(&dir).await;
    let muxed = mux_cover(&dir, "withcover.mp4", &video, &cover).await;
    let bytes = tokio::fs::read(&muxed).await.expect("muxed bytes");
    let base = serve_files(vec![("/video.mp4".to_owned(), bytes)]).await;
    let url = format!("{base}/video.mp4");
    assert!(
        detected_pic(&url).await.is_some(),
        "ffprobe must detect the attached picture"
    );
    let out = dir.join("thumb.jpg");
    let source = generate_thumbnail(&url, Some(3.0), &out, &loopback_allow(), &SystemDns)
        .await
        .expect("cover extraction from the served fixture");
    assert_eq!(source, ThumbnailSource::CoverArt);
    let image = tokio::fs::read(&out).await.expect("cached cover");
    assert_jpeg(&image);
    let (r, g, b) = average_rgb(&out).await;
    assert!(
        r > 150.0 && r > g + 60.0 && r > b + 60.0,
        "thumbnail must be the red cover, not a testsrc frame (r={r:.0} g={g:.0} b={b:.0})"
    );
}

/// A broken attached picture (truncated, undecodable) falls back to the
/// frame grab rather than leaving no thumbnail.
#[tokio::test]
async fn broken_cover_art_falls_back_to_the_frame() {
    if !require_ffmpeg().await {
        return;
    }
    let dir = scratch_dir("brokencover");
    tokio::fs::create_dir_all(&dir).await.expect("scratch dir");
    let video = render_video(&dir).await;
    let cover = render_red_cover(&dir).await;
    // Corrupt the middle of the PNG (same length): the container still
    // tags it attached_pic, but no decoder can read it.
    let mut broken = tokio::fs::read(&cover).await.expect("cover bytes");
    let mid = broken.len() / 2;
    for byte in broken.iter_mut().take(mid + 50).skip(mid) {
        *byte ^= 0xFF;
    }
    let broken_cover = dir.join("broken.png");
    tokio::fs::write(&broken_cover, &broken)
        .await
        .expect("broken cover");
    let muxed = mux_cover(
        &dir,
        "withbroken.mp4",
        &video,
        broken_cover.to_str().expect("utf8 broken path"),
    )
    .await;
    let bytes = tokio::fs::read(&muxed).await.expect("muxed bytes");
    let base = serve_files(vec![("/video.mp4".to_owned(), bytes)]).await;
    let url = format!("{base}/video.mp4");
    assert!(
        detected_pic(&url).await.is_some(),
        "the broken picture is still detected as attached_pic"
    );
    let out = dir.join("thumb.jpg");
    let source = generate_thumbnail(&url, Some(3.0), &out, &loopback_allow(), &SystemDns)
        .await
        .expect("broken cover still yields a thumbnail via the frame fallback");
    assert_eq!(source, ThumbnailSource::Frame);
    assert_jpeg(&tokio::fs::read(&out).await.expect("cached frame"));
}

/// Pure ffprobe-document parsing: the happy path finds the first picture.
#[test]
fn ffprobe_json_finds_first_attached_pic() {
    let doc = br#"{
        "streams": [
            {"index": 0, "disposition": {"attached_pic": 0}},
            {"index": 1, "disposition": {"attached_pic": 1}},
            {"index": 2, "disposition": {"attached_pic": 1}}
        ]
    }"#;
    assert_eq!(attached_pic_index_from_ffprobe_json(doc), Some(1));
}

/// Pure ffprobe-document parsing: malformed documents degrade to `None`
/// (frame fallback), mirroring the previous field-by-field read.
#[test]
fn ffprobe_json_malformed_is_none() {
    // No picture flagged.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 0, "disposition": {"attached_pic": 0}}]}"#
        ),
        None
    );
    // Missing / null / wrong-type `streams`.
    assert_eq!(attached_pic_index_from_ffprobe_json(br#"{}"#), None);
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": null}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": "oops"}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": {}}"#),
        None
    );
    // Not an object / not JSON at all.
    assert_eq!(attached_pic_index_from_ffprobe_json(br#"[]"#), None);
    assert_eq!(attached_pic_index_from_ffprobe_json(br#"null"#), None);
    assert_eq!(attached_pic_index_from_ffprobe_json(b"not json"), None);
    assert_eq!(attached_pic_index_from_ffprobe_json(b""), None);
    // Missing or non-numeric `disposition` / `attached_pic` counts as no
    // picture for that stream.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": [{"index": 0}]}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": [{"index": 0, "disposition": {}}]}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 0, "disposition": null}]}"#
        ),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 0, "disposition": "oops"}]}"#
        ),
        None
    );
    for bad_pic in [
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": 0}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": 2}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": "1"}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": true}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": null}}]}"#,
    ] {
        assert_eq!(
            attached_pic_index_from_ffprobe_json(bad_pic.as_bytes()),
            None,
            "attached_pic {bad_pic} must not match"
        );
    }
    // Missing or non-numeric `index` is skipped.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": "1", "disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": null, "disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    // An index that does not fit `u32` is skipped.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 4294967296, "disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    // Serde structs also accept sequences; arrays are not streams even
    // when their positions look field-shaped.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": [[0, {"attached_pic": 1}]]}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"[[{"index": 0}]]"#),
        None
    );
}

/// One malformed stream entry never hides a later attached picture.
#[test]
fn ffprobe_json_skips_malformed_entries() {
    let doc = br#"{
        "streams": [
            {"index": "oops", "disposition": {"attached_pic": 1}},
            {"index": 0, "disposition": "oops"},
            "oops",
            42,
            null,
            {"index": 3, "disposition": {"attached_pic": 1}}
        ]
    }"#;
    assert_eq!(attached_pic_index_from_ffprobe_json(doc), Some(3));
}
