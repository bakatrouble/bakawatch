//! SponsorBlock segments for YouTube items (SYNC-259).
//!
//! Spike result: the pinned yt-dlp crate exposes no SponsorBlock field on
//! `Video` (its `-J` output carries none without `--sponsorblock-mark`, a
//! second extractor run), so the segments come from the SponsorBlock
//! `skipSegments` API by YouTube video id, fetched once per item at resolve
//! time through the media egress.
//!
//! The API base URL is configuration (`MEDIA__SPONSORBLOCK_BASE_URL`) and
//! defaults to the public SponsorBlock API ([`DEFAULT_API_BASE_URL`]); an
//! empty value turns the fetch off, so every item plays as before. Any
//! failure (no id, transport error, bad body) also leaves the item without
//! segments. Only `skip` segments in the known categories are kept.

use std::time::Duration;

use bakawatch_schema::room::{SPONSOR_CATEGORIES, SponsorSegment};
use serde::Deserialize;
use url::Url;

use crate::model::ResolvedMedia;
use crate::upstream::upstream_buffered_client;

#[cfg(test)]
mod tests;

/// Per-request budget for the SponsorBlock fetch (connect + body).
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(5);
/// Most segments kept for one item; the rest are dropped after sorting.
pub const MAX_SEGMENTS: usize = 100;
/// The public SponsorBlock API, the default base for `skipSegments`.
pub const DEFAULT_API_BASE_URL: &str = "https://sponsor.ajay.app";

/// One GET against the SponsorBlock API. The real one uses the media egress;
/// tests use a fake. `None` on any failure.
pub trait SegmentTransport {
    /// Fetch the response body for `url`.
    fn get(&self, url: &str) -> impl std::future::Future<Output = Option<String>> + Send;
}

/// [`SegmentTransport`] over the buffered media egress client.
pub struct ReqwestSegments {
    client: reqwest::Client,
}

impl ReqwestSegments {
    /// Build from the shared buffered media egress client.
    ///
    /// # Errors
    /// The TLS backend failing to initialize.
    pub fn with_upstream() -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: upstream_buffered_client()?,
        })
    }
}

impl SegmentTransport for ReqwestSegments {
    async fn get(&self, url: &str) -> Option<String> {
        let response = tokio::time::timeout(FETCH_TIMEOUT, self.client.get(url).send())
            .await
            .ok()?
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        tokio::time::timeout(FETCH_TIMEOUT, response.text())
            .await
            .ok()?
            .ok()
    }
}

/// YouTube video id of a watch, short, shorts, embed, or live URL.
#[must_use]
pub fn youtube_video_id(source_url: &str) -> Option<String> {
    let url = Url::parse(source_url).ok()?;
    let host = url
        .host_str()?
        .trim_start_matches("www.")
        .to_ascii_lowercase();
    let mut segments = url.path_segments().into_iter().flatten();
    let id = match host.as_str() {
        "youtu.be" => segments.next()?.to_owned(),
        "youtube.com" | "m.youtube.com" | "youtube-nocookie.com" => match segments.next()? {
            "watch" => url
                .query_pairs()
                .find(|(key, _)| key == "v")
                .map(|(_, value)| value.into_owned())?,
            "shorts" | "embed" | "live" | "v" => segments.next()?.to_owned(),
            _ => return None,
        },
        _ => return None,
    };
    is_video_id(&id).then_some(id)
}

/// YouTube ids are 11 characters of `[A-Za-z0-9_-]`.
fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// One entry of the `skipSegments` response. Other fields are ignored.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSegment {
    segment: [f64; 2],
    category: String,
    action_type: String,
}

/// Parse a `skipSegments` body into item segments. Entries that are malformed,
/// not `skip`, or in an unknown category are dropped one by one. Spans are
/// truncated to whole ms, clamped to the item duration when known, sorted by start,
/// and capped at [`MAX_SEGMENTS`]. A body that is not a JSON array reads as no
/// segments.
#[must_use]
pub fn parse_segments(body: &str, duration_ms: Option<u64>) -> Vec<SponsorSegment> {
    let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(body) else {
        return Vec::new();
    };
    let mut segments: Vec<SponsorSegment> = entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value::<RawSegment>(entry).ok())
        .filter(|raw| raw.action_type == "skip")
        .filter(|raw| SPONSOR_CATEGORIES.contains(&raw.category.as_str()))
        .filter_map(|raw| span(&raw, duration_ms))
        .collect();
    segments.sort_by_key(|segment| segment.start_ms);
    segments.truncate(MAX_SEGMENTS);
    segments
}

/// Whole milliseconds of a span end in seconds; `None` for negative,
/// non-finite, or out-of-range values.
fn secs_to_ms(secs: f64) -> Option<u64> {
    u64::try_from(Duration::try_from_secs_f64(secs).ok()?.as_millis()).ok()
}

/// One raw span in ms, or `None` when it is empty, negative, non-finite, or
/// starts past the duration.
fn span(raw: &RawSegment, duration_ms: Option<u64>) -> Option<SponsorSegment> {
    let [start, end] = raw.segment;
    let start_ms = secs_to_ms(start)?;
    let mut end_ms = secs_to_ms(end)?;
    if let Some(limit) = duration_ms {
        if start_ms >= limit {
            return None;
        }
        end_ms = end_ms.min(limit);
    }
    (end_ms > start_ms).then(|| SponsorSegment {
        start_ms,
        end_ms,
        category: raw.category.clone(),
        action_type: raw.action_type.clone(),
    })
}

/// The `skipSegments` request URL: `{base}/api/skipSegments` with the video
/// id, every known category, and the `skip` action type. `None` when the base
/// is not a valid URL.
#[must_use]
pub fn request_url(base: &str, video_id: &str) -> Option<String> {
    // A base with a path prefix keeps it: the join needs a trailing slash.
    let root = if base.ends_with('/') {
        base.to_owned()
    } else {
        format!("{base}/")
    };
    let mut url = Url::parse(&root).ok()?.join("api/skipSegments").ok()?;
    let categories = serde_json::to_string(&SPONSOR_CATEGORIES).ok()?;
    url.query_pairs_mut()
        .append_pair("videoID", video_id)
        .append_pair("categories", &categories)
        .append_pair("actionType", "skip");
    Some(url.into())
}

/// Fetch and parse the segments of one video. Empty on any failure.
pub async fn fetch_segments<T: SegmentTransport>(
    transport: &T,
    base: &str,
    video_id: &str,
    duration_ms: Option<u64>,
) -> Vec<SponsorSegment> {
    let Some(url) = request_url(base, video_id) else {
        tracing::debug!("sponsorblock base url is not a valid URL");
        return Vec::new();
    };
    let Some(body) = transport.get(&url).await else {
        tracing::debug!("sponsorblock fetch failed; item plays without segments");
        return Vec::new();
    };
    parse_segments(&body, duration_ms)
}

/// Attach SponsorBlock segments to a resolved YouTube item. A no-op when the
/// base URL is not configured, the source is not YouTube, or the client
/// cannot be built.
pub async fn enrich_resolved(resolved: &mut ResolvedMedia, source_url: &str, base: Option<&str>) {
    let (Some(base), Some(video_id)) = (base, youtube_video_id(source_url)) else {
        return;
    };
    let Ok(transport) = ReqwestSegments::with_upstream() else {
        return;
    };
    let duration_ms = resolved
        .duration_secs
        .and_then(|secs| secs.checked_mul(1000));
    resolved.sponsor_segments = fetch_segments(&transport, base, &video_id, duration_ms).await;
}
