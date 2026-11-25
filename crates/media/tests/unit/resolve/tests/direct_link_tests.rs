//! Generic-extractor direct-link fallback: detection and the served
//! `Content-Type` check, against loopback fixture servers (no internet).

use std::sync::Arc;

use axum::Router;
use axum::http::header::CONTENT_TYPE;
use axum::routing::get;

use super::*;
use bakawatch_media::resolve::check::{CheckDeps, CheckReport};
use bakawatch_media::resolve::cors_probe::{CorsProbe, ReqwestTransport};
use bakawatch_media::resolve::direct_link::verify_serves_media;
use bakawatch_media::resolve::direct_link::{content_type_is_media, is_generic_direct_link};
use bakawatch_media::ytdlp::FormatInfo;
use bakawatch_schema::shared::PlaybackMode;

/// Serve one path with a fixed `Content-Type` on loopback; returns its URL.
async fn serve_content_type(path: &'static str, content_type: &'static str) -> String {
    let app = Router::new().route(
        path,
        get(move || async move { ([(CONTENT_TYPE, content_type)], "#EXTM3U\n") }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fixture listener");
    let addr = listener.local_addr().expect("fixture addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("fixture serves");
    });
    format!("http://{addr}{path}")
}

/// `127.0.0.1` allowlist entry for the loopback fixture server.
fn loopback_allow() -> AllowList {
    AllowList::from_entries(&["127.0.0.1".to_owned()]).expect("loopback allowlist parses")
}

/// The crate keeps no top-level single format, so the generic extractor's
/// direct-link fallback reaches the pipeline as an empty `formats` list.
fn generic_fallback() -> FakeExtractor {
    let (mut extractor, _) = FakeExtractor::ok(Vec::new());
    "generic".clone_into(&mut extractor.extractor);
    extractor
}

fn loopback_cors() -> CorsProbe<ReqwestTransport> {
    CorsProbe::new(ReqwestTransport::with_upstream().expect("egress client builds"))
}

#[tokio::test]
async fn text_plain_fallback_is_not_playable() {
    let url = serve_content_type("/text/nope", "text/plain").await;
    let allow = loopback_allow();
    let dns = FakeDns;
    let extractor = generic_fallback();
    let cors = loopback_cors();
    let err = resolve_media_source(input(&url, &allow, &dns, &extractor, &cors))
        .await
        .expect_err("a text page is not media");
    match err {
        ResolveFailure::MetadataFailed(message) => {
            assert!(
                message.contains("not a media file"),
                "message must name the problem, got {message:?}"
            );
            assert!(
                message.contains("text/plain"),
                "message must report the served type, got {message:?}"
            );
        }
        other => panic!("expected MetadataFailed, got {other:?}"),
    }
}

#[tokio::test]
async fn text_plain_fallback_maps_to_the_not_playable_report() {
    let url = serve_content_type("/text/nope", "text/plain").await;
    let deps = CheckDeps {
        extractor: generic_fallback(),
        cors: Arc::new(loopback_cors()),
        dns: FakeDns,
        allow: loopback_allow(),
        jellyfin: Vec::new(),
    };
    let report = bakawatch_media::resolve::check::check(&deps, &url, 4096)
        .await
        .expect("URL is well formed");
    match report {
        CheckReport::Unplayable(unplayable) => {
            assert_eq!(unplayable.failure_reason, "metadata_failed");
            assert!(
                unplayable.message.contains("not a media file"),
                "tester message must say it is not media, got {:?}",
                unplayable.message
            );
        }
        CheckReport::Playable(playable) => {
            panic!("a text page must not be playable: {playable:?}")
        }
    }
}

#[tokio::test]
async fn video_webm_fallback_stays_playable() {
    // Real extensionless media: the fallback is accepted when the server
    // serves an actual video type.
    let url = serve_content_type("/no-cors/generic", "video/webm").await;
    let allow = loopback_allow();
    let dns = FakeDns;
    let extractor = generic_fallback();
    let cors = loopback_cors();
    let resolved = resolve_media_source(input(&url, &allow, &dns, &extractor, &cors))
        .await
        .expect("video/webm resolves");
    assert_eq!(resolved.source_kind, SourceKind::Extracted);
    assert_eq!(resolved.playback_mode, PlaybackMode::Relay);
}

#[tokio::test]
async fn octet_stream_fallback_stays_playable() {
    let url = serve_content_type("/files/blob", "application/octet-stream").await;
    let allow = loopback_allow();
    let dns = FakeDns;
    let extractor = generic_fallback();
    let cors = loopback_cors();
    resolve_media_source(input(&url, &allow, &dns, &extractor, &cors))
        .await
        .expect("octet-stream is download-only media, not a text page");
}

#[tokio::test]
async fn hls_content_type_fallback_stays_playable() {
    let url = serve_content_type(
        "/stream/live",
        "application/vnd.apple.mpegurl; charset=utf-8",
    )
    .await;
    let allow = loopback_allow();
    let dns = FakeDns;
    let extractor = generic_fallback();
    let cors = loopback_cors();
    resolve_media_source(input(&url, &allow, &dns, &extractor, &cors))
        .await
        .expect("an HLS manifest is media");
}

#[tokio::test]
async fn verified_content_type_is_only_probed_for_the_generic_fallback() {
    // A real extractor's formats are trusted as before: no extra probe runs,
    // so a bogus transport answer cannot change the outcome.
    let url = serve_content_type("/text/nope", "text/plain").await;
    let allow = loopback_allow();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(&url, &allow, &dns, &extractor, &cors))
        .await
        .expect("non-generic extracts are unaffected");
    assert_eq!(resolved.streams.len(), 1);
}

#[test]
fn detection_matches_the_direct_link_fallback_shapes() {
    let url = "https://cdn.example/noext";
    let (mut generic, _) = FakeExtractor::ok(Vec::new());
    generic.extractor = "generic".to_owned();
    assert!(is_generic_direct_link(&info_of(&generic), url));

    // A format list carrying the input URL with an unknown extension is the
    // same fallback when a crate version keeps the single format.
    let (mut single, _) = FakeExtractor::ok(vec![unknown_format(url)]);
    single.extractor = "generic".to_owned();
    assert!(is_generic_direct_link(&info_of(&single), url));

    // A recognized extension means yt-dlp probed the content type itself.
    let (mut known, _) = FakeExtractor::ok(vec![progressive(720)]);
    known.extractor = "generic".to_owned();
    assert!(!is_generic_direct_link(&info_of(&known), url));

    // Only the generic extractor's fallback is checked.
    let (mut other, _) = FakeExtractor::ok(Vec::new());
    other.extractor = "youtube".to_owned();
    assert!(!is_generic_direct_link(&info_of(&other), url));
}

#[test]
fn media_content_types_are_recognized() {
    for media in [
        "video/mp4",
        "VIDEO/WEBM",
        "video/webm; codecs=vp9",
        "audio/mpeg",
        "application/vnd.apple.mpegurl",
        "application/x-mpegurl",
        "application/dash+xml",
        "application/octet-stream",
        "binary/octet-stream",
    ] {
        assert!(content_type_is_media(media), "{media} is media");
    }
    for text in [
        "text/plain",
        "text/html; charset=utf-8",
        "application/json",
        "application/xml",
        "",
    ] {
        assert!(!content_type_is_media(text), "{text} is not media");
    }
}

#[tokio::test]
async fn probe_without_a_content_type_is_inconclusive() {
    // A transport that never answers leaves the verdict to the CORS probe.
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    verify_serves_media(&cors, "https://cdn.example/noext")
        .await
        .expect("an unanswered probe is not a rejection");
}

fn unknown_format(url: &str) -> FormatInfo {
    FormatInfo {
        format_id: "0".to_owned(),
        url: Some(url.to_owned()),
        ext: "bin".to_owned(),
        height: None,
        width: None,
        video_codec: None,
        audio_codec: None,
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

/// The `VideoInfo` a fake extractor returns for `extractor`.
fn info_of(extractor: &FakeExtractor) -> VideoInfo {
    VideoInfo {
        title: "Fake Video".to_owned(),
        author: None,
        duration_secs: None,
        is_live: false,
        formats: extractor.formats.clone(),
        subtitles: Vec::new(),
        language: None,
        extractor: extractor.extractor.clone(),
        chapters: Vec::new(),
    }
}
