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
