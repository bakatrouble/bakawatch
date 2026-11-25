//! HLS playlist rewrite for the media proxy (T21).
//!
//! [`ProxyHls`] is the production [`HlsRewrite`] impl, wired in the API
//! proxy route. The handler buffers an HLS body and calls it;
//! every URI in the playlist becomes a same-origin `/api/media/proxy/{token}`
//! path, minted through [`mint_or_reuse`](super::mint::mint_or_reuse) so each
//! child passes the SSRF gate (T18) carrying the parent token's referer,
//! user agent and room context.
//!
//! URI kinds covered (master + media playlists, parsed with `m3u8-rs`
//! 6.0.1 — never a handrolled playlist parser): variant playlists (including
//! `#EXT-X-I-FRAME-STREAM-INF`), segments, `#EXT-X-KEY` URI, `#EXT-X-MAP`
//! URI, `#EXT-X-MEDIA` URI, `#EXT-X-SESSION-DATA` URI and session keys, plus
//! the tags the parser keeps opaque (`#EXT-X-PART`, `#EXT-X-PRELOAD-HINT`,
//! `#EXT-X-RENDITION-REPORT`) via their `URI="..."` attributes. Relative
//! URIs resolve against the playlist URL first.
//!
//! A child that fails the SSRF check is dropped: its line becomes an
//! `#EXT-X-PROXY-BLOCKED` comment (the private URL is not echoed, and is
//! never passed through). The rewrite is textual, so the original line
//! layout, comments and unknown tags survive byte-for-byte; only URI values
//! change. Rewritten bodies are served as `application/vnd.apple.mpegurl`.
//!
//! Rewritten bodies are cached in-process, keyed by playlist URL hash
//! (bounded LRU, short TTL).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use m3u8_rs::{Playlist, SessionDataField};
use url::Url;

use super::hls_cache::{HLS_REWRITE_CACHE_TTL_SECS, HlsCache};
use super::hooks::{HlsRewrite, HlsRewriteOutcome};
use super::mint::MintError;
use super::mint::mint_or_reuse;
use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_store::Store;
use bakawatch_store::tokens::{MintMeta, ProxyPayload, url_sha256_hex};

/// Content type of every rewritten playlist.
pub const REWRITTEN_CONTENT_TYPE: &str = "application/vnd.apple.mpegurl; charset=utf-8";

/// Line replacing a dropped child: no URL is echoed (it is private by
/// definition) and nothing passes through to the browser.
const BLOCKED_COMMENT: &str = "#EXT-X-PROXY-BLOCKED: child URI dropped (SSRF)";

/// Production [`HlsRewrite`]: SSRF-gated child mint + bounded rewrite cache.
/// Generic over DNS so tests inject a fake resolver (no network).
#[derive(Clone, Debug)]
pub struct ProxyHls<D> {
    store: Store,
    dns: D,
    allow: AllowList,
    cache: Arc<Mutex<HlsCache>>,
    ttl: Duration,
}

impl<D> ProxyHls<D> {
    /// Rewrite with the default 15 s cache TTL.
    pub fn new(store: Store, dns: D, allow: AllowList) -> Self {
        Self {
            store,
            dns,
            allow,
            cache: Arc::new(Mutex::new(HlsCache::default())),
            ttl: Duration::from_secs(HLS_REWRITE_CACHE_TTL_SECS),
        }
    }

    /// Override the cache TTL (tests use `Duration::ZERO` for always-miss).
    #[must_use]
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }
}

impl<D> HlsRewrite for ProxyHls<D>
where
    D: DnsLookup + Clone + Send + Sync,
{
    #[allow(
        clippy::cast_possible_truncation,
        reason = "epoch millis fit u64 for millennia; `as` cannot wrap."
    )]
    async fn rewrite_playlist(
        &self,
        body: Vec<u8>,
        _content_type: String,
        target_url: String,
        payload: ProxyPayload,
    ) -> HlsRewriteOutcome {
        let Ok(text) = std::str::from_utf8(&body) else {
            return HlsRewriteOutcome::Passthrough;
        };
        if !looks_like_playlist(text) {
            return HlsRewriteOutcome::Passthrough;
        }
        let key = url_sha256_hex(&target_url);
        let now = Instant::now();
        if let Some(hit) = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key, now)
        {
            return HlsRewriteOutcome::Rewritten {
                body: hit.body,
                content_type: hit.content_type,
            };
        }
        let Ok(base) = Url::parse(&target_url) else {
            return HlsRewriteOutcome::Passthrough;
        };
        let Ok(playlist) = m3u8_rs::parse_playlist_res(&body) else {
            return HlsRewriteOutcome::Passthrough;
        };
        let urls = collect_child_urls(&playlist, text, &base);
        let meta = MintMeta {
            playlist_body: None,
            referer: payload.referer.clone(),
            user_agent: payload.user_agent.clone(),
            room_id: payload.room_id.clone(),
            media_id: payload.media_id.clone(),
        };
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut map = HashMap::new();
        let mut blocked = HashSet::new();
        for url in urls {
            match mint_or_reuse(
                &self.store,
                &self.dns,
                &self.allow,
                &url,
                meta.clone(),
                now_ms,
            )
            .await
            {
                Ok(token) => {
                    map.insert(url, format!("/api/media/proxy/{token}"));
                }
                Err(MintError::SsrfBlocked(_)) => {
                    blocked.insert(url);
                }
                Err(MintError::Store(_)) => {
                    // Store down: serve the playlist unchanged rather than
                    // half-rewritten. Fail-open here is safe (no SSRF bypass:
                    // every minted child was still gated).
                    return HlsRewriteOutcome::Passthrough;
                }
            }
        }
        let rewritten = rewrite_body(text, &base, &map, &blocked);
        tracing::debug!(minted = map.len(), blocked = blocked.len(), "hls rewrite");
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put(
                key,
                rewritten.clone().into_bytes(),
                REWRITTEN_CONTENT_TYPE.to_owned(),
                now,
                self.ttl,
            );
        HlsRewriteOutcome::Rewritten {
            body: rewritten.into_bytes(),
            content_type: REWRITTEN_CONTENT_TYPE.to_owned(),
        }
    }
}

/// Body sniff: only `#EXTM3U` playlists are rewritten (the handler already
/// applied the cheaper URL/content-type hint).
fn looks_like_playlist(text: &str) -> bool {
    text.trim_start_matches(|c: char| c == '\u{FEFF}' || c.is_whitespace())
        .starts_with("#EXTM3U")
}

/// Resolve one child URI against the playlist URL; absolute http(s) only.
fn resolve_child(base: &Url, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let absolute = base.join(raw).ok()?;
    match absolute.scheme() {
        "http" | "https" => Some(absolute.to_string()),
        _ => None,
    }
}

fn push_uri(out: &mut Vec<String>, uri: &str) {
    if !uri.trim().is_empty() {
        out.push(uri.to_owned());
    }
}

/// All raw child URIs: typed extraction via `m3u8-rs` plus a textual
/// `URI="..."` harvest for tags the parser keeps opaque (`EXT-X-PART`,
/// `EXT-X-PRELOAD-HINT`, `EXT-X-RENDITION-REPORT`). Bare URI lines
/// (variants, segments) are collected by the caller-side line scan.
fn collect_raw_uris(playlist: &Playlist, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    match playlist {
        Playlist::MasterPlaylist(master) => {
            for variant in &master.variants {
                push_uri(&mut out, &variant.uri);
            }
            for alternative in &master.alternatives {
                if let Some(uri) = &alternative.uri {
                    push_uri(&mut out, uri);
                }
            }
            for key in &master.session_key {
                if let Some(uri) = &key.0.uri {
                    push_uri(&mut out, uri);
                }
            }
            for data in &master.session_data {
                if let SessionDataField::Uri(uri) = &data.field {
                    push_uri(&mut out, uri);
                }
            }
        }
        Playlist::MediaPlaylist(media) => {
            for segment in &media.segments {
                push_uri(&mut out, &segment.uri);
                if let Some(key) = &segment.key
                    && let Some(uri) = &key.uri
                {
                    push_uri(&mut out, uri);
                }
                if let Some(map) = &segment.map {
                    push_uri(&mut out, &map.uri);
                }
            }
        }
    }
    for line in text.lines() {
        collect_uri_attrs(line, &mut out);
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            out.push(trimmed.to_owned());
        }
    }
    out
}

/// Resolve + dedupe, preserving first-seen order.
#[must_use]
pub fn collect_child_urls(playlist: &Playlist, text: &str, base: &Url) -> Vec<String> {
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    for raw in collect_raw_uris(playlist, text) {
        if let Some(absolute) = resolve_child(base, &raw)
            && seen.insert(absolute.clone())
        {
            urls.push(absolute);
        }
    }
    urls
}

/// Earliest `URI="..."` / `URI='...'` attribute in `rest` (no regex crate).
fn next_uri_attr(rest: &str) -> Option<(usize, char)> {
    let double = rest.find("URI=\"").map(|pos| (pos, '"'));
    let single = rest.find("URI='").map(|pos| (pos, '\''));
    match (double, single) {
        (Some((a, qa)), Some((b, qb))) => Some(if a < b { (a, qa) } else { (b, qb) }),
        (Some(found), None) | (None, Some(found)) => Some(found),
        (None, None) => None,
    }
}

fn collect_uri_attrs(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some((pos, quote)) = next_uri_attr(rest) {
        let after = &rest[pos + 5..];
        let Some(end) = after.find(quote) else {
            break;
        };
        out.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
}

/// Substitute `URI="..."` attributes with proxy paths. Returns the rewritten
/// line and whether a blocked child forces the whole line to be dropped.
fn rewrite_uri_attrs<S: std::hash::BuildHasher>(
    line: &str,
    base: &Url,
    map: &HashMap<String, String, S>,
    blocked: &HashSet<String, S>,
) -> (String, bool) {
    let mut out = String::with_capacity(line.len());
    let mut cursor = line;
    let mut dropped = false;
    while let Some((pos, quote)) = next_uri_attr(cursor) {
        let value_start = pos + 5;
        let after = &cursor[value_start..];
        let Some(end) = after.find(quote) else {
            break;
        };
        out.push_str(&cursor[..value_start]);
        let raw = &after[..end];
        match resolve_child(base, raw) {
            Some(absolute) if map.contains_key(&absolute) => {
                out.push_str(&map[&absolute]);
            }
            Some(absolute) if blocked.contains(&absolute) => {
                dropped = true;
                out.push_str(raw);
            }
            _ => out.push_str(raw),
        }
        out.push(quote);
        cursor = &after[end + 1..];
    }
    out.push_str(cursor);
    (out, dropped)
}

/// Rewrite one line: tag-line URI attributes, or a bare URI line (variants,
/// segments). Blocked children become [`BLOCKED_COMMENT`].
fn rewrite_line<S: std::hash::BuildHasher>(
    line: &str,
    base: &Url,
    map: &HashMap<String, String, S>,
    blocked: &HashSet<String, S>,
) -> String {
    if line.trim_start().starts_with('#') {
        let (rewritten, dropped) = rewrite_uri_attrs(line, base, map, blocked);
        return if dropped {
            BLOCKED_COMMENT.to_owned()
        } else {
            rewritten
        };
    }
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return line.to_owned();
    }
    match resolve_child(base, trimmed) {
        Some(absolute) => {
            if let Some(path) = map.get(&absolute) {
                let indent = line.len() - line.trim_start().len();
                format!("{}{path}", &line[..indent])
            } else if blocked.contains(&absolute) {
                BLOCKED_COMMENT.to_owned()
            } else {
                line.to_owned()
            }
        }
        None => line.to_owned(),
    }
}

#[must_use]
pub fn rewrite_body<S: std::hash::BuildHasher>(
    text: &str,
    base: &Url,
    map: &HashMap<String, String, S>,
    blocked: &HashSet<String, S>,
) -> String {
    text.lines()
        .map(|line| rewrite_line(line, base, map, blocked))
        .collect::<Vec<_>>()
        .join("\n")
}
