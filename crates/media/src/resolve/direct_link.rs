//! Generic-extractor direct-link fallback check.
//!
//! When yt-dlp's generic extractor cannot identify what a URL serves, it
//! returns the URL itself as a "direct video link":
//! `WARNING: [generic] URL could be a direct video link, returning it as
//! such.` — one format whose `url` is the input and whose `ext` is
//! `unknown_video` (or an allowed extension, e.g. from a URL path). yt-dlp
//! only takes that branch for bodies it cannot parse as HTML, so the result
//! is not evidence of media: a `text/plain` page lands here too.
//!
//! The pipeline therefore verifies the claim against what the upstream
//! actually serves: a non-media `Content-Type` means this is not playable.
//! The probe reuses the CORS prober's transport (the buffered egress client),
//! so it goes through the same upstream guard as every other media fetch.

use super::ResolveFailure;
use super::cors_probe::{CorsProbe, ProbeTransport};
use crate::ytdlp::VideoInfo;

/// `Extension::Unknown` as the yt-dlp crate spells it (`unknown_video` in the
/// raw JSON). The crate drops the top-level single-format record entirely, so
/// this only matters when a future version keeps it.
const UNKNOWN_EXT: &str = "bin";

/// yt-dlp extractor id of the generic extractor.
const GENERIC_EXTRACTOR: &str = "generic";

/// `Content-Type` essences that are browser-playable even though they are not
/// `video/*` or `audio/*`.
const MANIFEST_TYPES: &[&str] = &[
    "application/vnd.apple.mpegurl",
    "application/x-mpegurl",
    "application/dash+xml",
];

/// Download-only types with no media meaning: the bytes decide, and yt-dlp
/// already accepted them as a direct link.
const GENERIC_BINARY_TYPES: &[&str] = &["application/octet-stream", "binary/octet-stream"];

/// Whether a served `Content-Type` is media the room can play. Parameters
/// (`; charset=...`) and case are ignored.
#[must_use]
pub fn content_type_is_media(content_type: &str) -> bool {
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    essence.starts_with("video/")
        || essence.starts_with("audio/")
        || MANIFEST_TYPES.contains(&essence.as_str())
        || GENERIC_BINARY_TYPES.contains(&essence.as_str())
}

impl VideoInfo {
    /// True when `info` is the generic extractor's direct-link fallback for `url`.
    ///
    /// The yt-dlp crate's model keeps only `formats`, so the fallback's single
    /// top-level format arrives as an empty list; a format list with the input
    /// URL as its only entry and no known extension is the same signal.
    #[must_use]
    pub fn is_generic_direct_link(&self, url: &str) -> bool {
        if self.extractor != GENERIC_EXTRACTOR {
            return false;
        }
        if self.formats.is_empty() {
            return true;
        }
        self.formats.len() == 1
            && self.formats[0].url.as_deref() == Some(url)
            && self.formats[0].ext == UNKNOWN_EXT
    }
}

impl<T: ProbeTransport> CorsProbe<T> {
    /// Fail when the upstream serves `url` with a non-media `Content-Type`.
    ///
    /// An unanswered probe (no successful HEAD/GET, or no header) is
    /// inconclusive: the CORS probe that follows decides whether the host is
    /// reachable at all, and a host that hides its type is not rejected here.
    pub async fn verify_serves_media(&self, url: &str) -> Result<(), ResolveFailure> {
        let Some(content_type) = self.content_type(url).await else {
            return Ok(());
        };
        if content_type_is_media(&content_type) {
            return Ok(());
        }
        tracing::debug!(
            branch = "direct-link",
            media_host = %bakawatch_telemetry::redact::redact("url", url),
            "generic extractor fallback refused: non-media content type"
        );
        Err(ResolveFailure::MetadataFailed(format!(
            "this URL is not a media file (upstream Content-Type: {content_type})"
        )))
    }
}
