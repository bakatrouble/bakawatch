//! Background caption enrichment (N03).
//!
//! When `YOUTUBE_CAPTION_ENRICH` is true (API serve config,
//! default false — datacenter IP blocks), native-provider URLs (YouTube,
//! Vimeo) resolve via the iframe fast path with no yt-dlp extract, so their
//! items carry no caption tracks. Enrichment runs one extra extract through
//! the same wrapper and gate (T16) and hands the resulting tracks back for
//! the stored item.
//!
//! [`enrich_captions`] is the awaitable core (tests await it directly).
//! [`spawn_caption_enrichment`] is the non-blocking production entry point:
//! a `tokio` task that applies the tracks on success and does nothing on
//! failure — a failed enrichment leaves the stored item as is (warning
//! logged).

use super::captions::build_text_tracks;
use super::ladder::{PLAYBACK_MAX_HEIGHT, ytdlp_selection_args};
use super::{Extractor, TextTrack, is_native_provider};

/// Run one enrichment extract for `url` and return its caption tracks.
///
/// Returns `None` without any extract when enrichment is disabled or `url`
/// is not a native-provider URL, and on extract failure (warning logged).
/// A `Some` (even empty) means the caller may replace the stored tracks.
pub async fn enrich_captions<E: Extractor>(
    url: &str,
    enabled: bool,
    extractor: &E,
) -> Option<Vec<TextTrack>> {
    if !enabled || !is_native_provider(url) {
        return None;
    }
    let format_args = ytdlp_selection_args(PLAYBACK_MAX_HEIGHT);
    match extractor.extract(url, &format_args).await {
        Ok(info) => Some(build_text_tracks(&info.subtitles, info.language.as_deref())),
        Err(e) => {
            tracing::warn!(url, error = %e.0, "caption enrichment extract failed");
            None
        }
    }
}

/// Spawn [`enrich_captions`] in the background; `apply` stores the tracks
/// on success. Never fails the resolve: failures (and disabled/plain URLs)
/// simply skip `apply`, leaving the stored item untouched.
pub fn spawn_caption_enrichment<E, F>(
    url: String,
    enabled: bool,
    extractor: E,
    apply: F,
) -> tokio::task::JoinHandle<()>
where
    E: Extractor + Send + Sync + 'static,
    F: FnOnce(Vec<TextTrack>) + Send + 'static,
{
    tokio::spawn(async move {
        if let Some(tracks) = enrich_captions(&url, enabled, &extractor).await {
            apply(tracks);
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use yt_dlp::model::caption::{Extension, Subtitle};

    use super::*;
    use crate::resolve::ExtractFailure;
    use crate::ytdlp::VideoInfo;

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
                kind: super::super::captions::TrackKind::Subtitles,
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
}
