//! Proxy token minting (T20, PLAN §2.2): SSRF-gated, deduped by URL.
//!
//! [`mint_or_reuse`] SSRF-checks the URL, reuses the live token from the
//! by-url index (upgrading stale referer/room meta), or mints fresh.
//! [`mint_synthetic_playlist`] mints a token whose body is served
//! directly (paired-HLS master from T19), anchored to an SSRF-checked URL.
//! [`rewrite_paired_master_body`] (S09) rewrites a paired master first, so a
//! served synthetic body carries only same-origin proxy URLs; the handler
//! refuses bodies that still contain a raw URI
//! ([`synthetic_body_has_raw_uri`], fail closed).

use std::collections::{HashMap, HashSet};

use super::store::TokenStore;
use super::token::{MintError, MintMeta, ProxyPayload, generate_token, url_sha256_hex};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::DnsLookup;
use crate::storage::valkey::conn::MEDIA_PROXY_TTL_SECS;

pub async fn mint_or_reuse<S, D>(
    store: &S,
    dns: &D,
    allow: &AllowList,
    url: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    S: TokenStore,
    D: DnsLookup,
{
    crate::media::url_safety::assert_public_http_url_resolved_with_allowlist(url, dns, allow)?;
    let hash = url_sha256_hex(url);
    if let Some(existing_token) = store.by_url_get(&hash).await?
        && let Some(existing) = store.token_get(&existing_token).await?
    {
        let upgraded = apply_meta(existing.clone(), &meta);
        match upgraded {
            Some(next) => {
                store
                    .token_put(&existing_token, &next, MEDIA_PROXY_TTL_SECS)
                    .await?
            }
            None => {
                store
                    .token_refresh(&existing_token, MEDIA_PROXY_TTL_SECS)
                    .await?;
            }
        }
        store.by_url_refresh(&hash, MEDIA_PROXY_TTL_SECS).await?;
        return Ok(existing_token);
        // Dangling index (token key gone): fall through to a fresh mint.
    }
    let token = generate_token();
    let payload = ProxyPayload {
        url: url.to_owned(),
        playlist_body: meta.playlist_body,
        referer: meta.referer,
        user_agent: meta.user_agent,
        room_id: meta.room_id,
        media_id: meta.media_id,
        created_at_ms: now_ms,
    };
    store
        .token_put(&token, &payload, MEDIA_PROXY_TTL_SECS)
        .await?;
    store
        .by_url_put(&hash, &token, MEDIA_PROXY_TTL_SECS)
        .await?;
    Ok(token)
}

/// Mint a token whose body is served directly (paired-HLS master from T19).
/// `anchor_url` is SSRF-gated and stored for the proxy's check; the body is
/// never fetched. Always a fresh token with no by-url index (parity with old
/// `createSyntheticPlaylistUrl`).
pub async fn mint_synthetic_playlist<S, D>(
    store: &S,
    dns: &D,
    allow: &AllowList,
    playlist_body: String,
    anchor_url: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    S: TokenStore,
    D: DnsLookup,
{
    crate::media::url_safety::assert_public_http_url_resolved_with_allowlist(
        anchor_url, dns, allow,
    )?;
    let token = generate_token();
    let payload = ProxyPayload {
        url: anchor_url.to_owned(),
        playlist_body: Some(playlist_body),
        referer: meta.referer,
        user_agent: meta.user_agent,
        room_id: meta.room_id,
        media_id: meta.media_id,
        created_at_ms: now_ms,
    };
    store
        .token_put(&token, &payload, MEDIA_PROXY_TTL_SECS)
        .await?;
    Ok(token)
}

/// Comment replacing an SSRF-blocked paired child (same rule as T21 in
/// [`super::hls`]: the private URL is never echoed, never passed through).
pub const PAIRED_BLOCKED_COMMENT: &str = "#EXT-X-PROXY-BLOCKED: child URI dropped (SSRF)";

/// Fail-closed guard for served synthetic bodies: `true` when the body still
/// carries an absolute `http(s)` URI — a `URI="..."`/`URI='...'` attribute or
/// a bare URI line. The handler refuses such bodies with 500, so a future
/// regression cannot leak raw upstream URLs to browsers.
#[must_use]
pub fn synthetic_body_has_raw_uri(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    for marker in [
        "uri=\"http://",
        "uri=\"https://",
        "uri='http://",
        "uri='https://",
    ] {
        if lower.contains(marker) {
            return true;
        }
    }
    body.lines().any(|line| {
        let trimmed = line.trim_start().to_ascii_lowercase();
        trimmed.starts_with("http://") || trimmed.starts_with("https://")
    })
}

/// Rewrite a paired-HLS master so every absolute child URI becomes a
/// same-origin `/api/media/proxy/{token}` path, minted through
/// [`mint_or_reuse`] (SSRF-gated, deduped, room context in `meta`). A blocked
/// child is dropped with [`PAIRED_BLOCKED_COMMENT`]; a store failure is
/// returned so the caller fails closed instead of serving raw URLs.
pub async fn rewrite_paired_master_body<S, D>(
    store: &S,
    dns: &D,
    allow: &AllowList,
    body: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    S: TokenStore,
    D: DnsLookup,
{
    let mut candidates: Vec<String> = Vec::new();
    for line in body.lines() {
        let mut rest = line;
        while let Some((pos, quote)) = next_uri_attr(rest) {
            let after = &rest[pos + 5..];
            let Some(end) = after.find(quote) else {
                break;
            };
            let value = after[..end].trim();
            if is_absolute_http(value) && !candidates.iter().any(|seen| seen == value) {
                candidates.push(value.to_owned());
            }
            rest = &after[end + 1..];
        }
        let trimmed = line.trim();
        if !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && is_absolute_http(trimmed)
            && !candidates.iter().any(|seen| seen == trimmed)
        {
            candidates.push(trimmed.to_owned());
        }
    }
    if candidates.is_empty() {
        return Ok(body.to_owned());
    }
    let mut map = HashMap::new();
    let mut blocked = HashSet::new();
    for url in candidates {
        match mint_or_reuse(store, dns, allow, &url, meta.clone(), now_ms).await {
            Ok(token) => {
                map.insert(url, format!("/api/media/proxy/{token}"));
            }
            Err(MintError::SsrfBlocked(_)) => {
                blocked.insert(url);
            }
            Err(store_err @ MintError::Store(_)) => return Err(store_err),
        }
    }
    let mut rewritten = body
        .lines()
        .map(|line| rewrite_paired_line(line, &map, &blocked))
        .collect::<Vec<_>>()
        .join("\n");
    if body.ends_with('\n') {
        rewritten.push('\n');
    }
    Ok(rewritten)
}

fn is_absolute_http(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Earliest `URI="..."` / `URI='...'` attribute in `rest` (same scan as T21).
fn next_uri_attr(rest: &str) -> Option<(usize, char)> {
    let double = rest.find("URI=\"").map(|pos| (pos, '"'));
    let single = rest.find("URI='").map(|pos| (pos, '\''));
    match (double, single) {
        (Some((a, qa)), Some((b, qb))) => Some(if a < b { (a, qa) } else { (b, qb) }),
        (Some(found), None) | (None, Some(found)) => Some(found),
        (None, None) => None,
    }
}

/// Rewrite one paired-master line: tag-line `URI` attributes become proxy
/// paths, bare URI lines become proxy paths, blocked children become
/// [`PAIRED_BLOCKED_COMMENT`].
fn rewrite_paired_line(
    line: &str,
    map: &HashMap<String, String>,
    blocked: &HashSet<String>,
) -> String {
    if line.trim_start().starts_with('#') {
        let mut out = String::with_capacity(line.len());
        let mut cursor = line;
        let mut dropped = false;
        while let Some((pos, quote)) = next_uri_attr(cursor) {
            let after = &cursor[pos + 5..];
            let Some(end) = after.find(quote) else {
                break;
            };
            out.push_str(&cursor[..pos + 5]);
            let raw = after[..end].trim();
            if let Some(path) = map.get(raw) {
                out.push_str(path);
            } else if blocked.contains(raw) {
                dropped = true;
                out.push_str(raw);
            } else {
                out.push_str(&after[..end]);
            }
            out.push(quote);
            cursor = &after[end + 1..];
        }
        out.push_str(cursor);
        return if dropped {
            PAIRED_BLOCKED_COMMENT.to_owned()
        } else {
            out
        };
    }
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return line.to_owned();
    }
    if let Some(path) = map.get(trimmed) {
        let indent = line.len() - line.trim_start().len();
        format!("{}{path}", &line[..indent])
    } else if blocked.contains(trimmed) {
        PAIRED_BLOCKED_COMMENT.to_owned()
    } else {
        line.to_owned()
    }
}

fn apply_meta(mut existing: ProxyPayload, meta: &MintMeta) -> Option<ProxyPayload> {
    let changed = existing.referer != meta.referer
        || existing.user_agent != meta.user_agent
        || existing.room_id != meta.room_id
        || existing.media_id != meta.media_id;
    if !changed {
        return None;
    }
    existing.referer.clone_from(&meta.referer);
    existing.user_agent.clone_from(&meta.user_agent);
    existing.room_id.clone_from(&meta.room_id);
    existing.media_id.clone_from(&meta.media_id);
    Some(existing)
}
