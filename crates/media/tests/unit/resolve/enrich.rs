use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use yt_dlp::model::caption::{Extension, Subtitle};

use bakawatch_media::resolve::enrich::*;
use bakawatch_media::resolve::{ExtractFailure, Extractor, TextTrack};
use bakawatch_media::ytdlp::VideoInfo;

struct FakeExtractor {
    calls: Arc<AtomicUsize>,
    subtitles: Vec<Subtitle>,
    fail: bool,
}

impl FakeExtractor {
    fn ok(subtitles: Vec<Subtitle>) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                calls: calls.clone(),
                subtitles,
                fail: false,
            },
            calls,
        )
    }

    fn failing() -> (Self, Arc<AtomicUsize>) {
        let (ext, calls) = Self::ok(Vec::new());
        (Self { fail: true, ..ext }, calls)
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
        _format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err(ExtractFailure("boom".to_owned()));
        }
        Ok(VideoInfo {
            title: "Fake Video".to_owned(),
            duration_secs: Some(60),
            author: None,
            is_live: false,
            formats: Vec::new(),
            subtitles: self.subtitles.clone(),
            language: Some("en".to_owned()),
            extractor: "youtube".to_owned(),
            chapters: Vec::new(),
        })
    }
}

fn subtitle(lang: &str) -> Subtitle {
    Subtitle {
        language_code: Some(lang.to_owned()),
        language_name: Some(lang.to_owned()),
        url: format!("https://timedtext.example/{lang}.vtt"),
        extension: Extension::Vtt,
        is_automatic: false,
    }
}

const NATIVE_URL: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
const PLAIN_URL: &str = "https://cdn.example/clip.mp4";

#[tokio::test]
async fn flag_off_makes_no_call() {
    let (extractor, calls) = FakeExtractor::ok(vec![subtitle("en")]);
    let tracks = enrich_captions(NATIVE_URL, false, &extractor).await;
    assert!(tracks.is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn flag_on_calls_enrichment_once_for_native_url() {
    let (extractor, calls) = FakeExtractor::ok(vec![subtitle("en")]);
    let tracks = enrich_captions(NATIVE_URL, true, &extractor)
        .await
        .expect("native enriches");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].language.as_deref(), Some("en"));
}

#[tokio::test]
async fn flag_on_ignores_plain_url() {
    let (extractor, calls) = FakeExtractor::ok(vec![subtitle("en")]);
    let tracks = enrich_captions(PLAIN_URL, true, &extractor).await;
    assert!(tracks.is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn enrichment_failure_leaves_item_intact() {
    let (extractor, calls) = FakeExtractor::failing();
    let mut stored = vec![subtitle("en")]
        .into_iter()
        .map(|s| TextTrack {
            id: "en-1".to_owned(),
            src: s.url.clone(),
            label: "en".to_owned(),
            language: s.language_code.clone(),
            kind: bakawatch_media::resolve::captions::TrackKind::Subtitles,
            track_type: "vtt".to_owned(),
            is_default: true,
            needs_mint: true,
        })
        .collect::<Vec<_>>();
    let before = stored.clone();
    if let Some(tracks) = enrich_captions(NATIVE_URL, true, &extractor).await {
        stored = tracks;
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(stored, before);
}
