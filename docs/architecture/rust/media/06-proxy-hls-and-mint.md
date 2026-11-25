# Proxy token mint and HLS rewrite

Files: `crates/media/src/proxy/mint.rs`, `crates/media/src/proxy/hls.rs`,
`crates/media/src/proxy/hls_cache.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `mint.rs` | `MintError`, `mint_or_reuse`, `mint_synthetic_playlist`, paired-master rewriting | `bakawatch_store::tokens` (`MEDIA_PROXY_TTL_SECS`, `MintMeta`, `ProxyPayload`, `TokenStoreError`, `generate_token`, `url_sha256_hex`), `bakawatch_egress::guard`, `thiserror`, `std::collections` |
| `hls.rs` | `ProxyHls`, child-URI collection and textual rewrite | `m3u8-rs`, `url`, `bakawatch_store` (`Store`, `tokens::{MintMeta, ProxyPayload, url_sha256_hex}`), `bakawatch_egress::guard`, `hls_cache`, `hooks`, `mint`, `std::sync::Mutex` |
| `hls_cache.rs` | bounded LRU of rewritten playlists | `std::collections`, `std::time` |

The mint functions store `bakawatch_store::tokens::ProxyPayload` records through
`Store::tokens`; the SSRF gate is `bakawatch_egress::guard`. Tokens live
`MEDIA_PROXY_TTL_SECS` (7 days, a sliding TTL refreshed by every proxy hit).

## `proxy/mint.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `MintError` | `enum { SsrfBlocked(#[from] UrlSafetyError), Store(#[from] TokenStoreError) }` | `"refusing to proxy unsafe URL: {0}"`; store errors are transparent |
| `PAIRED_BLOCKED_COMMENT` | `"#EXT-X-PROXY-BLOCKED: child URI dropped (SSRF)"` | Comment replacing a blocked paired child |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `mint_or_reuse` | `async <D: DnsLookup>(store, dns, allow, url, meta: MintMeta, now_ms: u64) -> Result<String, MintError>` | SSRF-checks the URL, computes `url_sha256_hex(url)`, and looks up the by-url index then the token. A live token is reused: differing referer/UA/room/media are written back (`token_put`), unchanged meta gets `token_refresh`, the by-url index is refreshed, and the existing token is returned. A dangling index (token key gone) falls through to a fresh mint: `generate_token()`, payload from `meta` (with `created_at_ms = now_ms`), `token_put` + `by_url_put` | DNS lookup; Valkey reads and writes (2–4 commands) | `SsrfBlocked`, `Store` |
| `mint_synthetic_playlist` | `async <D: DnsLookup>(store, dns, allow, playlist_body: String, anchor_url: &str, meta, now_ms) -> Result<String, MintError>` | Mints a token whose body is served directly (paired-HLS master). The anchor is SSRF-gated and stored as `url` for the handler's check; the body is never fetched. Always a fresh token, no by-url index | DNS; one `token_put` | as above |
| `rewrite_paired_master_body` | `async <D: DnsLookup>(store, dns, allow, body: &str, meta, now_ms) -> Result<String, MintError>` | Collects absolute `http(s)` child URIs (tag `URI="…"`/`URI='…'` attributes and bare lines), deduped in encounter order. Empty list returns the body unchanged. Each child is minted through `mint_or_reuse` → `/api/media/proxy/{token}`; a blocked child becomes `PAIRED_BLOCKED_COMMENT`; a store error is returned so the caller fails closed. Rewrites every line; a trailing newline of the input is preserved explicitly | DNS per child; Valkey writes | `SsrfBlocked` is absorbed per child (line dropped); `Store` returned |
| `is_absolute_http` (private) | `(value) -> bool` | Lowercased prefix `http://` or `https://` | none | none |
| `next_uri_attr` (private) | `(rest) -> Option<(usize, char)>` | Earliest `URI="` or `URI='` and its quote | none | none |
| `rewrite_paired_line` (private) | `(line, map, blocked) -> String` | Tag line: each URI attribute replaced, and the whole line becomes `PAIRED_BLOCKED_COMMENT` when any child is blocked. Bare line: mapped path with the original indentation, blocked comment, or unchanged | none | none |
| `apply_meta` (private) | `(ProxyPayload, &MintMeta) -> Option<ProxyPayload>` | `None` when referer/UA/room/media are unchanged; else replaces all four | none | none |

Only absolute child URLs are minted in the paired master; relative children
(the generated master quotes absolute source URLs) cannot occur from
`model::build_paired_master`.

## `proxy/hls.rs`

`ProxyHls` is the production `HlsRewrite` impl. Every URI in a playlist becomes
a same-origin `/api/media/proxy/{token}` path, minted through `mint_or_reuse`
so each child passes the SSRF gate carrying the parent's referer, user agent
and room context.

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `REWRITTEN_CONTENT_TYPE` | `application/vnd.apple.mpegurl; charset=utf-8` | Content type of every rewritten playlist |
| `BLOCKED_COMMENT` (private) | `"#EXT-X-PROXY-BLOCKED: child URI dropped (SSRF)"` | Replaces a dropped child; the private URL is not echoed |
| `ProxyHls<D>` | `{ store: Store, dns: D, allow: AllowList, cache: Arc<Mutex<HlsCache>>, ttl: Duration }`, `Clone, Debug` | Production rewrite |

| Method | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `ProxyHls::new` | `(store, dns, allow) -> Self` | Cache TTL 15 s (`HLS_REWRITE_CACHE_TTL_SECS`), empty LRU | none | none |
| `ProxyHls::with_ttl` | `(self, ttl: Duration) -> Self` | Override the TTL (tests use zero for always-miss) | none | none |
| `impl HlsRewrite::rewrite_playlist` | `async (&self, body: Vec<u8>, _content_type, target_url: String, payload: ProxyPayload) -> HlsRewriteOutcome` | The rewrite flow below | DNS per child, Valkey writes per child, in-process cache insert | none surfaced; failures map to `Passthrough` |

### Rewrite flow

1. Non-UTF-8 body → `Passthrough`.
2. Body must start with `#EXTM3U` after BOM/whitespace (`looks_like_playlist`)
   → else `Passthrough`.
3. Cache lookup by `url_sha256_hex(target_url)`; a fresh entry returns
   `Rewritten` without work.
4. `Url::parse(target_url)` failure → `Passthrough`.
5. `m3u8_rs::parse_playlist_res(&body)` failure → `Passthrough`.
6. `collect_child_urls` = typed extraction plus a textual `URI="…"` harvest,
   each resolved against the playlist URL, absolute `http(s)` only, deduped in
   first-seen order.
7. `MintMeta` from the payload (`playlist_body: None`, same referer/UA/room/
   media), `now_ms` from the system clock.
8. For each child `mint_or_reuse`:
   * `Ok(token)` → map child → `/api/media/proxy/{token}`.
   * `SsrfBlocked` → put in the blocked set.
   * `Store(_)` → `Passthrough`: serve the playlist unchanged rather than
     half-rewritten. The comment calls this fail-open safe because every minted
     child was still gated.
9. `rewrite_body` (textual) and `tracing::debug!` with minted/blocked counts.
10. Cache insert and `Rewritten` with `REWRITTEN_CONTENT_TYPE`.

```mermaid
flowchart TD
  A["buffered body"] --> B{"UTF-8?"}
  B -->|"no"| P["Passthrough"]
  B -->|"yes"| C{"starts with #EXTM3U?"}
  C -->|"no"| P
  C -->|"yes"| D{"cache hit?"}
  D -->|"yes"| R["Rewritten from cache"]
  D -->|"no"| E{"URL and playlist parse?"}
  E -->|"no"| P
  E -->|"yes"| F["collect child URIs"]
  F --> G["mint each child"]
  G -->|"ok"| H["proxy path"]
  G -->|"SSRF blocked"| I["blocked set"]
  G -->|"store error"| P
  H --> J["rewrite_body"]
  I --> J
  J --> K["cache put"]
  K --> L["Rewritten"]
```

### URIs covered and rewrite helpers

Covered URI kinds (master and media playlists): variant playlists including
`#EXT-X-I-FRAME-STREAM-INF`, segments, `#EXT-X-KEY` URI, `#EXT-X-MAP` URI,
`#EXT-X-MEDIA` URI, `#EXT-X-SESSION-DATA` URI and session keys, plus the tags
the parser keeps opaque (`#EXT-X-PART`, `#EXT-X-PRELOAD-HINT`,
`#EXT-X-RENDITION-REPORT`) through their `URI="…"` attributes.

| Function | Signature | Purpose |
| --- | --- | --- |
| `looks_like_playlist` (private) | `(text) -> bool` | First non-BOM/whitespace chars are `#EXTM3U` |
| `resolve_child` (private) | `(base: &Url, raw) -> Option<String>` | Trim, join against the playlist URL, accept only `http`/`https` |
| `push_uri` (private) | `(&mut Vec<String>, uri)` | Push non-blank |
| `collect_raw_uris` (private) | `(&Playlist, text) -> Vec<String>` | Typed extraction (variants, alternatives, session key, session data URI, segments, segment key, map) plus a per-line `URI=` harvest and bare non-`#` lines |
| `collect_child_urls` | `(playlist, text, base) -> Vec<String>` | Resolve + dedupe, first-seen order |
| `next_uri_attr` (private) | `(rest) -> Option<(usize, char)>` | Earliest single- or double-quoted `URI=` |
| `collect_uri_attrs` (private) | `(line, &mut Vec<String>)` | Harvest every attribute value |
| `rewrite_uri_attrs` (private) | `(line, base, map, blocked) -> (String, bool)` | Substitute mapped values; a blocked child sets `dropped` and leaves the raw value (the whole line is then replaced) |
| `rewrite_line` (private) | `(line, base, map, blocked) -> String` | Tag line → attribute rewrite or `BLOCKED_COMMENT`; bare line → mapped path with original indentation, `BLOCKED_COMMENT`, or unchanged |
| `rewrite_body` | `(text, base, map, blocked) -> String` | Maps every line and joins with `\n` |

`rewrite_body` is textual: comments, unknown tags and line layout survive; only
URI values change. Because it splits with `str::lines` and joins with `\n`, a
trailing newline in the input is not reproduced (the paired-master rewriter in
`mint.rs` re-adds it explicitly; the HLS rewrite path does not).

## `proxy/hls_cache.rs`

| Item | Value / Shape | Purpose |
| --- | --- | --- |
| `HLS_REWRITE_CACHE_MAX_ENTRIES` | `256` | Capacity |
| `HLS_REWRITE_CACHE_TTL_SECS` | `15` | TTL |
| `HlsCache` | `{ entries: HashMap<String, HlsCacheEntry>, order: VecDeque<String> }`, `Debug, Default` | Bounded LRU keyed by playlist URL hash |
| `HlsCacheEntry` | `{ body: Vec<u8>, content_type: String, expires_at: Instant }`, `Debug, Clone` | Cached rewritten body |

| Method | Signature | Purpose |
| --- | --- | --- |
| `HlsCache::get` | `(&mut self, key, now: Instant) -> Option<HlsCacheEntry>` | Clone when fresh; an expired entry is removed from both maps; a hit is touched to the back |
| `HlsCache::put` | `(&mut self, key, body, content_type, now, ttl)` | Replace + touch an existing key; otherwise evict oldest entries while at capacity, push the key, insert with `expires_at = now + ttl` |
| `HlsCache::touch` (private) | `(&mut self, key)` | Move the key to the back |

Expiry is lazy on read: no background task. A poisoned mutex is handled with
`PoisonError::into_inner` by the caller, so lock poisoning never panics a
request.
