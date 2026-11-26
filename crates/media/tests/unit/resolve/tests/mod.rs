//! Pipeline tests with fakes: no network, no yt-dlp binary.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bakawatch_media::resolve::cors_probe::{
    CorsProbe, ProbeMethod, ProbeResponse, ProbeTransport, Verdict,
};
use std::sync::Mutex;

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::{DnsLookup, DnsLookupError};
use bakawatch_media::resolve::ladder::{
    PLAYBACK_MAX_HEIGHT, ytdlp_format_args, ytdlp_selection_args,
};
use bakawatch_media::resolve::{ExtractFailure, Extractor, ResolveFailure, ResolveInput};
use bakawatch_media::resolve::{resolve_media_source, shape_jellyfin_emby};
use bakawatch_media::ytdlp::{FormatInfo, VideoInfo};
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::shared::PlaybackMode;
use yt_dlp::model::caption::{Extension, Subtitle};
use yt_dlp::model::chapter::Chapter;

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
    author: Option<String>,
    extractor: String,
    chapters: Vec<Chapter>,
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
                author: None,
                extractor: "fake".to_owned(),
                chapters: Vec::new(),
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

#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake of an async trait for hermetic tests; nothing to await."
)]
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
            author: self.author.clone(),
            is_live: false,
            formats: self.formats.clone(),
            subtitles: self.subtitles.clone(),
            language: self.language.clone(),
            extractor: self.extractor.clone(),
            chapters: self.chapters.clone(),
        })
    }
}

struct FakeProbe {
    verdict: Verdict,
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake of an async trait for hermetic tests; nothing to await."
)]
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
            content_type: Some("video/webm".to_owned()),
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
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

fn input<'a, E: Extractor, T: ProbeTransport>(
    url: &'a str,
    allow: &'a AllowList,
    dns: &'a FakeDns,
    extractor: &'a E,
    cors: &'a CorsProbe<T>,
) -> ResolveInput<'a, E, T> {
    ResolveInput {
        url,
        name: None,
        allow,
        dns,
        extractor,
        cors,
        jellyfin: &[],
    }
}

mod args_tests;
mod audio_lang_tests;
mod chapter_tests;
mod direct_link_tests;
mod ladder_tests;
mod paired_tests;
mod pipeline_tests;
