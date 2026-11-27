//! The live extractor wrapper: same URL serialises, different URLs overlap.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bakawatch_media::resolve::{ExtractFailure, Extractor};
use bakawatch_media::ytdlp::VideoInfo;
use bakawatch_media::ytdlp::locked::LockedExtractor;

#[derive(Clone)]
struct CountingExtract {
    active: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
}

impl CountingExtract {
    fn new() -> Self {
        Self {
            active: Arc::new(AtomicUsize::new(0)),
            peak: Arc::new(AtomicUsize::new(0)),
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl Extractor for CountingExtract {
    async fn extract(
        &self,
        _url: &str,
        _format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let running = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(running, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(120)).await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        Err(ExtractFailure("fake extract".to_owned()))
    }
}

#[tokio::test]
async fn same_url_extracts_do_not_overlap() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let inner = CountingExtract::new();
    let locked = LockedExtractor::new(&inner, &store, 30_000, None);

    let (first, second) = tokio::join!(
        locked.extract("https://example.test/same", &[]),
        locked.extract("https://example.test/same", &[]),
    );
    assert!(first.is_err() && second.is_err());
    assert_eq!(
        inner.peak.load(Ordering::SeqCst),
        1,
        "the URL lock must serialise extracts"
    );
    assert_eq!(inner.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn different_urls_extract_concurrently() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let inner = CountingExtract::new();
    let locked = LockedExtractor::new(&inner, &store, 30_000, None);

    let (first, second) = tokio::join!(
        locked.extract("https://example.test/one", &[]),
        locked.extract("https://example.test/two", &[]),
    );
    assert!(first.is_err() && second.is_err());
    assert_eq!(
        inner.peak.load(Ordering::SeqCst),
        2,
        "different URLs must run in parallel"
    );
}
