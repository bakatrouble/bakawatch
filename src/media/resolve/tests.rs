//! Pipeline tests with fakes: no network, no yt-dlp binary.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::cors_probe::{CorsProbe, ProbeMethod, ProbeResponse, ProbeTransport, Verdict};
use std::sync::Mutex;

use super::ladder::{PLAYBACK_MAX_HEIGHT, ytdlp_format_args, ytdlp_selection_args};
use super::{ExtractFailure, Extractor, PlaybackMode, ResolveFailure, ResolveInput, SourceKind};
use super::{resolve_media_source, shape_jellyfin_emby};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};
use crate::media::ytdlp::{FormatInfo, VideoInfo};
use yt_dlp::model::caption::{Extension, Subtitle};

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        if hostname == "resolved-private.test" {
            return Ok(vec!["10.1.2.3".parse().unwrap()]);
        }
        Ok(vec!["93.184.216.34".parse().unwrap()])
    }
}

struct FakeExtractor {
    called: Arc<AtomicBool>,
    formats: Vec<FormatInfo>,
    fail: bool,
    seen_args: Arc<Mutex<Vec<String>>>,
    subtitles: Vec<Subtitle>,
    language: Option<String>,
}

impl FakeExtractor {
    fn ok(formats: Vec<FormatInfo>) -> (Self, Arc<AtomicBool>) {
        let (ext, called, _) = Self::ok_with_args(formats);
        (ext, called)
    }

    fn ok_with_args(formats: Vec<FormatInfo>) -> (Self, Arc<AtomicBool>, Arc<Mutex<Vec<String>>>) {
        let called = Arc::new(AtomicBool::new(false));
        let seen_args = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                called: called.clone(),
                formats,
                fail: false,
                seen_args: seen_args.clone(),
                subtitles: Vec::new(),
                language: None,
            },
            called,
            seen_args,
        )
    }

    fn failing() -> (Self, Arc<AtomicBool>) {
        let (ext, called) = Self::ok(Vec::new());
        (Self { fail: true, ..ext }, called)
    }
}

impl Extractor for FakeExtractor {
    async fn extract(
        &self,
        _url: &str,
        format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        self.called.store(true, Ordering::SeqCst);
        *self.seen_args.lock().unwrap() = format_args.to_vec();
        if self.fail {
            return Err(ExtractFailure("boom".to_owned()));
        }
        Ok(VideoInfo {
            title: "Fake Video".to_owned(),
            duration_secs: Some(120),
            is_live: false,
            formats: self.formats.clone(),
            subtitles: self.subtitles.clone(),
            language: self.language.clone(),
        })
    }
}

struct FakeProbe {
    verdict: Verdict,
}

impl ProbeTransport for FakeProbe {
    async fn fetch(&self, _method: ProbeMethod, _url: &str) -> Option<ProbeResponse> {
        let (status, acao) = match self.verdict {
            Verdict::Allowed => (200, Some("*".to_owned())),
            Verdict::Blocked => (200, None),
            Verdict::Unreachable => return None,
        };
        Some(ProbeResponse {
            status,
            allow_origin: acao,
        })
    }
}

fn progressive(height: u32) -> FormatInfo {
    FormatInfo {
        format_id: format!("f{height}"),
        url: Some(format!("https://cdn.example/{height}.mp4")),
        ext: "mp4".to_owned(),
        height: Some(height),
        width: None,
        video_codec: Some("avc1.640028".to_owned()),
        audio_codec: Some("mp4a.40.2".to_owned()),
        filesize: None,
    }
}

fn input<'a, E: Extractor, T: ProbeTransport>(
    url: &'a str,
    allow: &'a AllowList,
    dns: &'a FakeDns,
    extractor: &'a E,
    cors: &'a CorsProbe<T>,
    force_ytdlp: bool,
) -> ResolveInput<'a, E, T> {
    ResolveInput {
        url,
        name: None,
        force_ytdlp,
        allow,
        dns,
        extractor,
        cors,
    }
}

#[tokio::test]
async fn native_youtube_path_skips_ytdlp() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Unreachable,
    });
    let resolved = resolve_media_source(input(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("native resolves");
    assert!(!called.load(Ordering::SeqCst));
    assert_eq!(resolved.source_kind, SourceKind::Native);
    assert_eq!(resolved.playback_mode, PlaybackMode::Direct);
    assert_eq!(resolved.text_tracks, Vec::new());
}

#[tokio::test]
async fn force_ytdlp_runs_extractor_for_native() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        &allow,
        &dns,
        &extractor,
        &cors,
        true,
    ))
    .await
    .expect("forced extract resolves");
    assert!(called.load(Ordering::SeqCst));
    assert_eq!(resolved.source_kind, SourceKind::Extracted);
}

#[tokio::test]
async fn ssrf_blocks_private_literal_before_extract() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "http://127.0.0.1:8096/videos/x",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("loopback is blocked");
    assert!(matches!(err, ResolveFailure::SsrfBlocked(_)));
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn ssrf_blocks_resolved_private_ip() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "https://resolved-private.test/v.mp4",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("resolved private IP is blocked");
    assert!(matches!(err, ResolveFailure::SsrfBlocked(_)));
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn ts_progressive_is_rejected() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "https://cdn.example/stream.ts",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("ts progressive is rejected");
    assert_eq!(err, ResolveFailure::UnsupportedFormat);
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn relay_for_soundcloud_despite_cors_allowed() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://soundcloud.com/artist/track",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("soundcloud resolves");
    assert_eq!(resolved.playback_mode, PlaybackMode::Relay);
}

#[tokio::test]
async fn relay_when_cors_blocked() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Blocked,
    });
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("blocked resolves to relay");
    assert_eq!(resolved.playback_mode, PlaybackMode::Relay);
}

#[tokio::test]
async fn direct_when_cors_allowed() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("allowed resolves direct");
    assert_eq!(resolved.playback_mode, PlaybackMode::Direct);
    assert_eq!(resolved.title, "Fake Video");
    assert_eq!(resolved.duration_secs, Some(120));
}

#[tokio::test]
async fn extract_failure_is_metadata_failed() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::failing();
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("extract failure surfaces");
    assert!(matches!(err, ResolveFailure::MetadataFailed(_)));
}

#[test]
fn ladder_and_format_args_share_the_cap() {
    assert_eq!(PLAYBACK_MAX_HEIGHT, 1080);
    let args = super::ladder::ytdlp_format_args("https://example.com/v", PLAYBACK_MAX_HEIGHT);
    assert!(args.iter().any(|a| a.contains("height<=1080")));
}

#[test]
fn selection_args_are_the_format_args_selection() {
    let selection = ytdlp_selection_args(PLAYBACK_MAX_HEIGHT);
    let full = ytdlp_format_args("https://example.com/v", PLAYBACK_MAX_HEIGHT);
    for flag in &selection {
        assert!(full.contains(flag), "full dump args miss {flag}");
    }
    assert!(selection.iter().any(|a| a.contains("height<=1080")));
    assert!(selection.iter().any(|a| a.contains("res:1080")));
    assert!(!selection.iter().any(|a| a.contains("1440")));
}

#[tokio::test]
async fn resolver_passes_1080_capped_args_to_extract() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _, seen_args) = FakeExtractor::ok_with_args(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("extract resolves");
    let seen = seen_args.lock().unwrap().clone();
    assert_eq!(seen, ytdlp_selection_args(PLAYBACK_MAX_HEIGHT));
    assert!(!seen.iter().any(|a| a.contains("1440")));
}

fn subtitle(lang: &str, automatic: bool) -> Subtitle {
    Subtitle {
        language_code: Some(lang.to_owned()),
        language_name: Some(format!("{lang}-name")),
        url: format!("https://timedtext.example/{lang}.vtt"),
        extension: Extension::Vtt,
        is_automatic: automatic,
    }
}

#[tokio::test]
async fn extracted_path_fills_text_tracks_with_default() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (mut extractor, _, _) = FakeExtractor::ok_with_args(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    extractor.subtitles = vec![subtitle("es", false), subtitle("en", true)];
    extractor.language = Some("en".to_owned());
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("extract resolves");
    assert_eq!(resolved.text_tracks.len(), 2);
    let en = resolved
        .text_tracks
        .iter()
        .find(|t| t.language.as_deref() == Some("en"))
        .expect("en track");
    assert!(en.is_default);
    assert!(resolved.text_tracks.iter().filter(|t| t.is_default).count() == 1);
    assert!(resolved.text_tracks.iter().all(|t| t.needs_mint));
}

#[test]
fn jellyfin_emby_hls_is_shaped() {
    let shaped = shape_jellyfin_emby(
        "https://jellyfin.example/videos/1/main.m3u8?MediaSourceId=abc&api_key=k",
    );
    assert!(shaped.contains("VideoCodec=h264"));
    assert!(shaped.contains("AudioCodec=aac"));
}
