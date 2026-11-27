//! SSRF-gated, deduped proxy-token mint.
//!
//! The payload and the helpers live in [`bakawatch_store::repos::tokens`], the
//! token repo is reached through the store handle, and the SSRF gate lives
//! in [`bakawatch_egress::guard`]. Tests exercise these functions against
//! the live Valkey backend.

use std::collections::{HashMap, HashSet};

use bakawatch_store::Store;
use bakawatch_store::repos::tokens::{
    MintMeta, ProxyPayload, TokenStoreError, generate_token, url_sha256_hex,
};
use bakawatch_store::valkey::MEDIA_PROXY_TTL_SECS;
use thiserror::Error;

use bakawatch_egress::guard::{
    AllowList, DnsLookup, UrlSafetyError, assert_public_http_url_resolved_with_allowlist,
};

/// Mint failures.
#[derive(Debug, Error)]
pub enum MintError {
    /// The URL (or playlist anchor) failed the SSRF gate.
    #[error("refusing to proxy unsafe URL: {0}")]
    SsrfBlocked(#[from] UrlSafetyError),
    /// The token store failed.
    #[error(transparent)]
    Store(#[from] TokenStoreError),
}

/// Comment replacing an SSRF-blocked paired child (same rule as HLS rewrite in the
/// HLS layer: the private URL is never echoed, never passed through).
pub const PAIRED_BLOCKED_COMMENT: &str = "#EXT-X-PROXY-BLOCKED: child URI dropped (SSRF)";

/// SSRF-gated, deduped mint: SSRF-checks the URL, reuses the live token from
/// the by-url index (upgrading stale referer/room meta), or mints fresh.
pub async fn mint_or_reuse<D>(
    store: &Store,
    dns: &D,
    allow: &AllowList,
    url: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    D: DnsLookup,
{
    assert_public_http_url_resolved_with_allowlist(url, dns, allow)?;
    let hash = url_sha256_hex(url);
    if let Some(existing_token) = store.tokens.by_url_get(&hash).await?
        && let Some(existing) = store.tokens.token_get(&existing_token).await?
    {
        let upgraded = apply_meta(existing.clone(), &meta);
        match upgraded {
            Some(next) => {
                store
                    .tokens
                    .token_put(&existing_token, &next, MEDIA_PROXY_TTL_SECS)
                    .await?;
            }
            None => {
                store
                    .tokens
                    .token_refresh(&existing_token, MEDIA_PROXY_TTL_SECS)
                    .await?;
            }
        }
        store
            .tokens
            .by_url_refresh(&hash, MEDIA_PROXY_TTL_SECS)
            .await?;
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
        .tokens
        .token_put(&token, &payload, MEDIA_PROXY_TTL_SECS)
        .await?;
    store
        .tokens
        .by_url_put(&hash, &token, MEDIA_PROXY_TTL_SECS)
        .await?;
    Ok(token)
}

/// Mint a token whose body is served directly (paired-HLS master from resolve).
/// `anchor_url` is SSRF-gated and stored for the proxy's check; the body is
/// never fetched. Always a fresh token with no by-url index.
pub async fn mint_synthetic_playlist<D>(
    store: &Store,
    dns: &D,
    allow: &AllowList,
    playlist_body: String,
    anchor_url: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    D: DnsLookup,
{
    assert_public_http_url_resolved_with_allowlist(anchor_url, dns, allow)?;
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
        .tokens
        .token_put(&token, &payload, MEDIA_PROXY_TTL_SECS)
        .await?;
    Ok(token)
}

/// Rewrite a paired-HLS master so every absolute child URI becomes a
/// same-origin `/api/media/proxy/{token}` path, minted through
/// [`mint_or_reuse`] (SSRF-gated, deduped, room context in `meta`). A blocked
/// child is dropped with [`PAIRED_BLOCKED_COMMENT`]; a store failure is
/// returned so the caller fails closed instead of serving raw URLs.
pub async fn rewrite_paired_master_body<D>(
    store: &Store,
    dns: &D,
    allow: &AllowList,
    body: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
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

/// Earliest `URI="..."` / `URI='...'` attribute in `rest`.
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
