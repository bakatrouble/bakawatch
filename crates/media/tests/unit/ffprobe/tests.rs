//! Unit + fixture coverage for the ffprobe module: whole-document parsing
//! (including the lenient handling of a malformed stream) and
//! the real attached-picture read.
//!
//! The pure tests build a synthetic, complete ffprobe document (the fields
//! easy-ffprobe requires), so they need no binaries. The fixture tests
//! report a loud skip when `ffprobe` is not on `PATH`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bakawatch_media::ffprobe::{attached_pic_index, probe_attached_pic};
use easy_ffprobe::FfProbe;

use crate::support::ffprobe_available;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// False (with a loud skip, not a silent pass) when ffprobe is unavailable.
fn require_ffprobe() -> bool {
    if !ffprobe_available() {
        eprintln!("SKIP ffprobe fixture test: ffprobe not on PATH");
        return false;
    }
    true
}

/// Unique scratch dir per test (parallel-safe within one process).
fn scratch_dir(name: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!(
        "bakawatch-ffprobe-{name}-{}-{seq}",
        std::process::id()
    ))
}

/// A complete `disposition` object (every flag easy-ffprobe requires).
fn disposition(attached_pic: i64) -> serde_json::Value {
    serde_json::json!({
        "attached_pic": attached_pic,
        "captions": 0,
        "clean_effects": 0,
        "comment": 0,
        "default": 0,
        "dependent": 0,
        "descriptions": 0,
        "dub": 0,
        "forced": 0,
        "hearing_impaired": 0,
        "karaoke": 0,
        "lyrics": 0,
        "metadata": 0,
        "non_diegetic": 0,
        "original": 0,
        "still_image": 0,
        "timed_thumbnails": 0,
        "visual_impaired": 0,
    })
}

/// One complete video stream; `index` is a JSON value so the malformed case
/// can put a non-numeric field where ffprobe writes a number.
fn video_stream(index: &serde_json::Value, attached_pic: i64) -> serde_json::Value {
    serde_json::json!({
        "index": index,
        "codec_type": "video",
        "codec_name": "h264",
        "codec_long_name": "H.264 / AVC",
        "width": 320,
        "height": 240,
        "coded_width": 320,
        "coded_height": 240,
        "has_b_frames": 2,
        "level": 12,
        "avg_frame_rate": "10/1",
        "r_frame_rate": "10/1",
        "time_base": "1/10240",
        "start_pts": 0,
        "codec_tag": "0x31637661",
        "disposition": disposition(attached_pic),
    })
}

/// A complete document: a plain video stream and an `attached_pic` stream
/// carrying `picture_index`, plus a 3 s `format` block.
fn document(picture_index: &serde_json::Value) -> Vec<u8> {
    format_document(&[
        video_stream(&serde_json::json!(0), 0),
        video_stream(picture_index, 1),
    ])
}

/// The same `format` block around arbitrary streams.
fn format_document(streams: &[serde_json::Value]) -> Vec<u8> {
    let nb_streams = streams.len();
    serde_json::json!({
        "streams": streams,
        "format": {
            "filename": "fixture.mp4",
            "nb_streams": nb_streams,
            "nb_programs": 0,
            "nb_stream_groups": 0,
            "format_name": "mov,mp4",
            "format_long_name": "QuickTime / MOV",
            "duration": "3.000000",
            "probe_score": 100,
        },
    })
    .to_string()
    .into_bytes()
}

/// One complete image stream, as ffprobe reports a PNG `attached_pic` cover:
/// video `codec_type`, but no `level` (and no `is_avc`, `profile`, ...).
fn image_stream(index: u64, attached_pic: i64) -> serde_json::Value {
    serde_json::json!({
        "index": index,
        "codec_type": "video",
        "codec_name": "png",
        "codec_long_name": "PNG (Portable Network Graphics) image",
        "width": 640,
        "height": 480,
        "coded_width": 640,
        "coded_height": 480,
        "has_b_frames": 0,
        "avg_frame_rate": "0/0",
        "r_frame_rate": "90000/1",
        "time_base": "1/90000",
        "start_pts": 0,
        "codec_tag": "0x0000",
        "disposition": disposition(attached_pic),
    })
}

/// Parse a ffprobe document exactly as `easy_ffprobe::ffprobe_async` does.
fn parse(bytes: &[u8]) -> Result<FfProbe, serde_json::Error> {
    serde_json::from_slice(bytes)
}

/// Serve `bytes` over HTTP on loopback; returns the file URL.
async fn serve_bytes(bytes: Vec<u8>) -> String {
    let app = axum::Router::new().route(
        "/video.mp4",
        axum::routing::get(move || {
            let bytes = bytes.clone();
            async move { ([(axum::http::header::CONTENT_TYPE, "video/mp4")], bytes) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fixture listener");
    let addr = listener.local_addr().expect("fixture addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("fixture serves");
    });
    format!("http://{addr}/video.mp4")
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

/// Mux a solid-red PNG cover onto `video` as an `attached_pic` stream;
/// returns the muxed file bytes.
async fn video_with_cover_art(dir: &Path) -> Vec<u8> {
    let video = render_video(dir).await;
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
    let muxed = dir.join("withcover.mp4");
    run_ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-i",
        &video,
        "-i",
        cover.to_str().expect("utf8 cover path"),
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
    tokio::fs::read(&muxed).await.expect("muxed bytes")
}

/// The complete document parses and yields both values the module reads.
#[test]
fn document_yields_duration_and_attached_picture() {
    let info = parse(&document(&serde_json::json!(1))).expect("synthetic document parses");
    assert_eq!(
        info.format.duration.map(|d| d.as_secs_f64()),
        Some(3.0),
        "duration comes from format"
    );
    assert_eq!(attached_pic_index(&info), Some(1), "first flagged stream");
}

/// An attached picture is an image stream, and ffprobe omits `level` for it.
/// The fork's optional `level` is what keeps such a document parsable;
/// crates.io 0.5.7 failed the whole parse (`Missing field level`) and lost
/// the picture.
#[test]
fn image_cover_stream_without_level_parses() {
    let bytes = format_document(&[video_stream(&serde_json::json!(0), 0), image_stream(1, 1)]);
    let info = parse(&bytes).expect("a PNG cover stream without level parses");
    assert_eq!(attached_pic_index(&info), Some(1));
}

/// One malformed stream field fails the whole parse, and a failed parse is
/// no attached picture (the caller falls back to the frame). This pins the
/// strict-parser behaviour that replaced the old lenient deserializers.
#[test]
fn malformed_stream_field_keeps_the_rest_of_the_document() {
    // The picture stream's index is not a number, so it cannot be placed:
    // only that stream is dropped and the document still parses.
    let bytes = document(&serde_json::json!("one"));
    let info = parse(&bytes).expect("document parses without the unusable stream");
    assert_eq!(info.streams.len(), 1);
    assert_eq!(attached_pic_index(&info), None);

    // A malformed body in the video stream keeps its index as Unknown, so the
    // picture stream after it is still reported.
    let mut doc: serde_json::Value =
        serde_json::from_slice(&document(&serde_json::json!(1))).unwrap();
    doc["streams"][0]["width"] = serde_json::Value::from("wide");
    let info = parse(&serde_json::to_vec(&doc).unwrap()).expect("document parses");
    assert_eq!(info.streams.len(), 2);
    assert_eq!(attached_pic_index(&info), Some(1));
}

/// A real fixture with embedded cover art: the attached picture is found by
/// its stream index. Needs the `ffmpeg` and `ffprobe` binaries.
#[tokio::test]
async fn probe_finds_the_attached_picture() {
    if !require_ffprobe() {
        return;
    }
    let dir = scratch_dir("cover");
    tokio::fs::create_dir_all(&dir).await.expect("scratch dir");
    let url = serve_bytes(video_with_cover_art(&dir).await).await;
    let parsed = url::Url::parse(&url).expect("fixture url");
    assert_eq!(
        probe_attached_pic(&parsed).await,
        Some(1),
        "the cover is the second mapped stream, after the video"
    );
}

/// A fixture without cover art reports no attached picture.
#[tokio::test]
async fn probe_reports_no_picture_without_cover_art() {
    if !require_ffprobe() {
        return;
    }
    let dir = scratch_dir("plain");
    tokio::fs::create_dir_all(&dir).await.expect("scratch dir");
    let video = render_video(&dir).await;
    let bytes = tokio::fs::read(&video).await.expect("fixture bytes");
    let url = serve_bytes(bytes).await;
    let parsed = url::Url::parse(&url).expect("fixture url");
    assert_eq!(probe_attached_pic(&parsed).await, None);
}
