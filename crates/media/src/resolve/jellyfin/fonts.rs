//! Fonts for styled (ASS/SSA) subtitle tracks.
//!
//! A track gets only the fonts its own file names: the `Fontname` of each
//! style and each `\fn` override. Candidates are the item's font attachments
//! and the server's fallback fonts (its "Fallback font folder"). Each chosen
//! font is copied into the static font cache, and the track carries those
//! cacheable `/api/fonts/{key}` URLs. Fonts are best-effort: a failed fetch
//! drops that font, never the item.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::time::Duration;

use reqwest::StatusCode;
use serde::Deserialize;
use url::Url;

use super::client::get_json;
use super::tracks::MediaAttachmentDto;
use crate::config::JellyfinServer;
use crate::fonts::{FontCache, font_url};
use crate::model::ResolveFailure;
use crate::upstream::upstream_buffered_client;
use bakawatch_schema::room::TextTrack;

/// Attempts per request of the font step, and the base wait between them.
const FETCH_ATTEMPTS: u32 = 3;
const RETRY_BACKOFF: Duration = Duration::from_millis(300);

/// One entry of `FallbackFont/Fonts`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct FallbackFontDto {
    name: String,
}

/// A font the server can supply: its family and its keyed upstream URL.
struct Candidate {
    family: String,
    url: Url,
}

/// Families a subtitle file names, lowercased: each style's `Fontname` and
/// each `\fn` override.
#[must_use]
pub fn referenced_families(ass: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for line in ass.lines() {
        let line = line.trim();
        if let Some(name) = line
            .strip_prefix("Style:")
            .and_then(|style| style.split(',').nth(1))
        {
            insert_family(&mut out, name);
        }
        let mut rest = line;
        while let Some(at) = rest.find("\\fn") {
            let after = &rest[at + 3..];
            let end = after.find(['\\', '}']).unwrap_or(after.len());
            insert_family(&mut out, &after[..end]);
            rest = &after[end..];
        }
    }
    out
}

fn insert_family(out: &mut HashSet<String>, raw: &str) {
    let family = raw.trim().to_lowercase();
    if !family.is_empty() {
        out.insert(family);
    }
}

/// Family of a font file. Fallback fonts are named `Family-Style-hash.ttf`;
/// a plain attachment name (no hash) is its own family.
#[must_use]
pub fn family_of(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    let mut parts: Vec<&str> = stem.split('-').collect();
    if parts.len() > 1 && parts.last().is_some_and(|part| is_hash(part)) {
        parts.pop();
        if parts.len() > 1 {
            parts.pop();
        }
    }
    parts.join("-").trim().to_lowercase()
}

fn is_hash(part: &str) -> bool {
    part.len() == 8 && part.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Give each styled text track the fonts its own file names, as static cache
/// URLs. Only styled (ASS/SSA) tracks change; WebVTT tracks keep none.
pub async fn attach_styled_fonts(
    server: &JellyfinServer,
    item_id: &str,
    source_id: &str,
    attachments: &[MediaAttachmentDto],
    tracks: &mut [TextTrack],
) {
    if !tracks.iter().any(is_styled) {
        return;
    }
    let candidates = candidates(server, item_id, source_id, attachments).await;
    let cache = FontCache::shared();
    // One stored font per upstream URL, shared by every track that names it.
    let mut stored: HashMap<String, String> = HashMap::new();
    for track in tracks.iter_mut().filter(|track| is_styled(track)) {
        track.fonts = fonts_for(&candidates, cache, track, &mut stored).await;
    }
}

fn is_styled(track: &TextTrack) -> bool {
    matches!(track.track_type.as_str(), "ass" | "ssa")
}

/// The item's own font attachments, then the server's fallback fonts.
async fn candidates(
    server: &JellyfinServer,
    item_id: &str,
    source_id: &str,
    attachments: &[MediaAttachmentDto],
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for attachment in attachments.iter().filter(|a| a.is_font()) {
        let Some(index) = attachment.index() else {
            continue;
        };
        let name = attachment.file_name().unwrap_or("font");
        if let Ok(url) = server.keyed_url(
            &format!("Videos/{item_id}/{source_id}/Attachments/{index}"),
            &[],
        ) {
            out.push(Candidate {
                family: family_of(name),
                url,
            });
        }
    }
    let fallback = fallback_fonts(server).await;
    for font in fallback {
        let path = format!("FallbackFont/Fonts/{}", percent_segment(&font.name));
        if let Ok(url) = server.keyed_url(&path, &[]) {
            out.push(Candidate {
                family: family_of(&font.name),
                url,
            });
        }
    }
    out
}

/// Run a request of the font step, retrying a failure a few times with a
/// growing wait before giving up.
async fn fetch_retried<T, F, Fut>(mut attempt: F) -> Result<T, ResolveFailure>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, ResolveFailure>>,
{
    let mut tries = 1;
    loop {
        match attempt().await {
            Err(error) if tries < FETCH_ATTEMPTS => {
                tracing::debug!(?error, tries, "font step request failed; retrying");
                tokio::time::sleep(RETRY_BACKOFF * tries).await;
                tries += 1;
            }
            result => return result,
        }
    }
}

/// The server's fallback font list; a list that stays unavailable is logged.
async fn fallback_fonts(server: &JellyfinServer) -> Vec<FallbackFontDto> {
    fetch_retried(|| get_json(server, "FallbackFont/Fonts", &[]))
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(?error, "Jellyfin fallback font list unavailable");
            Vec::new()
        })
}

/// The static cache URLs of the candidates this track's file names.
async fn fonts_for(
    candidates: &[Candidate],
    cache: &FontCache,
    track: &TextTrack,
    stored: &mut HashMap<String, String>,
) -> Vec<String> {
    let Ok(src) = Url::parse(&track.src) else {
        return Vec::new();
    };
    let Ok(script) = fetch_retried(|| fetch_bytes(&src)).await else {
        tracing::warn!("styled subtitle file unavailable; no fonts for this track");
        return Vec::new();
    };
    let wanted = referenced_families(&String::from_utf8_lossy(&script));
    let mut out = Vec::new();
    for candidate in candidates.iter().filter(|c| wanted.contains(&c.family)) {
        if let Some(url) = stored_font(candidate, cache, stored).await {
            out.push(url);
        }
    }
    out
}

/// The cache URL of one candidate font, fetching and storing it on first use.
async fn stored_font(
    candidate: &Candidate,
    cache: &FontCache,
    stored: &mut HashMap<String, String>,
) -> Option<String> {
    let upstream = candidate.url.to_string();
    if let Some(url) = stored.get(&upstream) {
        return Some(url.clone());
    }
    let url = store_candidate(candidate, cache).await?;
    stored.insert(upstream, url.clone());
    Some(url)
}

/// Fetch one candidate font and store it in the cache; `None` drops it.
async fn store_candidate(candidate: &Candidate, cache: &FontCache) -> Option<String> {
    let key = match fetch_retried(|| fetch_bytes(&candidate.url)).await {
        Ok(bytes) => cache.store(candidate.url.as_str(), &bytes).await.ok(),
        Err(_) => None,
    };
    if key.is_none() {
        tracing::warn!("subtitle font unavailable; dropped");
    }
    key.map(|key| font_url(&key))
}

/// GET the bytes of one keyed upstream URL. Errors never carry the URL.
async fn fetch_bytes(url: &Url) -> Result<Vec<u8>, ResolveFailure> {
    let client = upstream_buffered_client().map_err(|_| {
        ResolveFailure::MetadataFailed("resolver unavailable: egress client failed".to_owned())
    })?;
    let response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|_| ResolveFailure::SourceUnreachable("font source unreachable".to_owned()))?;
    if response.status() != StatusCode::OK {
        return Err(ResolveFailure::SourceUnreachable(
            "font source refused the request".to_owned(),
        ));
    }
    response
        .bytes()
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(|_| ResolveFailure::SourceUnreachable("font source unreadable".to_owned()))
}

/// Percent-encodes one path segment (anything but unreserved characters).
fn percent_segment(segment: &str) -> String {
    segment
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
