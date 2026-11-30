# Media proxy: clients, handler, route, headers, transport

Files: `crates/media/src/upstream.rs`, `crates/media/src/proxy/mod.rs`,
`handler.rs`, `routes.rs`, `hooks.rs`, `headers.rs`, `transport.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `upstream.rs` | shared reqwest clients over the in-process egress | `reqwest`, `bakawatch_egress::endpoint::proxy_url` |
| `proxy/mod.rs` | module inventory, re-exports | its submodules |
| `handler.rs` | `ProxyState`, `ProxyError`, `serve_proxy`, the per-request flow | `axum` (`Body`, `HeaderMap`, `StatusCode`, `Response`), `headers`, `hooks`, `transport`, `bakawatch_egress::guard`, `bakawatch_store` (`Store`, `tokens::{ProxyPayload, url_sha256_hex, synthetic_body_has_raw_uri}`, `valkey::MEDIA_PROXY_TTL_SECS`) |
| `routes.rs` | axum route + injected rate-limit/error seams | `axum` (`Path`, `Method`, `HeaderMap`, `Router`), `handler`, `hooks`, `transport`, `bakawatch_egress::guard::DnsLookup` |
| `hooks.rs` | `HlsRewriteOutcome`, `HlsRewrite` trait; stale-hook re-exports | `bakawatch_store::repos::tokens` |
| `headers.rs` | allowlisted response headers, UA default, HLS hint | `axum::http::{HeaderMap, HeaderValue}` |
| `transport.rs` | `UpstreamTransport`, `ReqwestUpstream`, manual redirect fetch | `reqwest`, `url`, `thiserror`, `bakawatch_store::repos::tokens::ProxyPayload`, `bakawatch_egress::guard`, `bakawatch_telemetry::redact`, `super::headers`, `crate::upstream::egress_client_builder` |

See [06-proxy-hls-and-mint.md](06-proxy-hls-and-mint.md) for token mint and the
HLS rewrite path.

## `upstream.rs` — media egress HTTP clients

Server-side media fetches go through the shared egress builder. Buffered callers
(CORS probe, SponsorBlock, the Jellyfin client) use `upstream_buffered_client`,
which is built on `build_upstream_client`. The media proxy transport builds its
own manual-redirect client on `egress_client_builder` (see below). Proxy handling
is explicit, never ambient.

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `UPSTREAM_CONNECT_TIMEOUT` | `Duration = 5 s` | TCP connect budget |
| `UPSTREAM_BUFFERED_TIMEOUT` | `Duration = 30 s` | Total budget for buffered rooms/playlist/metadata fetches only |
| `egress_client_builder` | `pub(crate) () -> Result<reqwest::ClientBuilder, reqwest::Error>` | `Client::builder().no_proxy()` (disables system proxy detection: `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY`, both cases), then `Proxy::all(proxy_url)?` when `bakawatch_egress::endpoint::proxy_url()` is set. Callers add their own timeouts and redirect policy |
| `build_upstream_client` | `(connect: Duration, total: Option<Duration>) -> Result<reqwest::Client, reqwest::Error>` | Connect timeout plus optional total timeout |
| `upstream_buffered_client` | `() -> Result<reqwest::Client, reqwest::Error>` | Connect + 30 s total; never for media segment streams |

Side effects: TLS backend initialisation; no network at build time. Errors:
`reqwest::Error` (TLS init; a proxy parse error is called a programming error
because the address comes from the egress). Without an installed endpoint
(tests), clients stay direct with ambient proxies disabled. OIDC traffic must
not use these clients (documented in the module header; the API `auth::oidc`
module owns the reason).

## `proxy/mod.rs`

Module inventory and re-exports:

```rust
pub mod handler; pub mod headers; pub mod hls; pub mod hls_cache;
pub mod hooks; pub mod mint; pub mod routes; pub mod transport;

pub use handler::{ProxyError, ProxyState, serve_proxy};
pub use headers::{DEFAULT_FETCH_UA, hls_target_hint, passthrough_headers, playlist_headers};
pub use hls::{ProxyHls, REWRITTEN_CONTENT_TYPE};
pub use hls_cache::{HLS_REWRITE_CACHE_MAX_ENTRIES, HLS_REWRITE_CACHE_TTL_SECS};
pub use hooks::{HlsRewrite, HlsRewriteOutcome, NoopStaleRefresh, StaleRefreshHook};
pub use mint::{MintError, PAIRED_BLOCKED_COMMENT, mint_or_reuse,
    mint_synthetic_playlist, rewrite_paired_master_body};
pub use routes::{router, router_with};
pub use transport::{ReqwestUpstream, UpstreamError, UpstreamRequest,
    UpstreamResponse, UpstreamTransport};
```

Named seams (from the module header): HLS rewrite (`HlsRewrite` /
`ProxyHls`), stale-upstream refresh (`StaleRefreshHook` / `NoopStaleRefresh`,
409 still returned), room deletion (`LiveRoomsRepo::room_exists`; deleted rooms
reject tokens with 404).

## `proxy/handler.rs`

`GET`/`HEAD /api/media/proxy/{token}`. Per request: load token → reject deleted
rooms → SSRF re-check the upstream URL → slide both TTLs → serve a synthetic
playlist directly, or fetch upstream with manual redirects (max 1 hop, each hop
re-checked). Stale statuses answer 409 and fire the stale hook; HLS playlists
go through the rewrite hook.

| Item | Shape | Purpose |
| --- | --- | --- |
| `ProxyError` | `{ status: StatusCode, message: &'static str, head_only: bool }`, `Clone, Copy, Debug` | Failure carried to the API crate. `head_only` selects a bare status (`HEAD`) vs an RFC 9457 problem body (`GET`) |
| `ProxyState<D, T, K, H>` | `{ store: Store, dns: D, upstream: T, stale_hook: K, hls: H, allow: AllowList }`, `Clone, Debug` | Shared state; generic over the DNS, transport, stale-hook and HLS seams so tests inject fakes |
| `PLAYLIST_CONTENT_TYPE` (private) | `application/vnd.apple.mpegurl; charset=utf-8` | Content type for directly served synthetic playlists |

### Functions

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `is_stale_upstream_status` | `(status: u16) -> bool` | True for `401, 403, 404, 410` — signed CDN URLs that died | none | none |
| `serve_proxy` | `async <D: DnsLookup, T: UpstreamTransport, K: StaleRefreshHook, H: HlsRewrite>(state, token, head_only, range: Option<String>) -> Result<Response, ProxyError>` | The whole request flow (below) | Valkey reads/writes, DNS for the guard, upstream HTTP | `ProxyError` |
| `proxy_handler` | `pub(crate) async (state, token, head_only, range, map_error: fn(ProxyError) -> Response) -> Response` | Calls `serve_proxy` and maps errors with the injected renderer. Carries the `@route`/`@return` doc annotations (200, 206, 404, 409, 429, 500, 502) | as `serve_proxy` | never returns `Err` |
| `load_payload` (private) | `async (state, token, head_only) -> Result<ProxyPayload, ProxyError>` | `store.tokens.token_get`; miss → 404 `"Proxy token expired"`; store error → 500 `store_unavailable`. When the payload names a room, `store.live.room_exists` must say true; false → 404 expired, error → 500 | Valkey reads | as described |
| `assert_upstream_allowed` (private) | `(state, url, head_only) -> Result<(), ProxyError>` | `guard::assert_public_http_url_resolved_with_allowlist`; failure logs `media proxy blocked upstream` and returns 403 `"Forbidden upstream"` | DNS lookup | 403 |
| `slide_ttls` (private) | `async (state, token, url, head_only) -> Result<(), ProxyError>` | `token_refresh(token, MEDIA_PROXY_TTL_SECS)` and `by_url_refresh(url_sha256_hex(url), ...)`; either error → 500 `store_unavailable` | Valkey writes | 500 |
| `serve_synthetic_playlist` (private) | `(body: &str, head_only) -> Result<Response, ProxyError>` | Fails closed: `tokens::synthetic_body_has_raw_uri(body)` → 500 `proxy_body_invalid` (guard against mint-layer regressions); else 200 with playlist headers, body omitted for `HEAD` | none | 500 |
| `rewritten_playlist` (private) | `async (state, payload, fetched, head_only, range) -> Option<Response>` | Rewrite only when not `HEAD`, upstream status 200, no client range, and `hls_target_hint(target, content_type)`; calls `state.hls.rewrite_playlist(body, content_type, target, payload)`; `Rewritten` → 200 playlist response; `Passthrough` → `None` | mints child tokens → Valkey writes + DNS (inside the hook) | none surfaced (falls through to passthrough) |
| `log_upstream_status` / `log_served` (private) | `(u16)` / `(u16, usize)` | `tracing::warn!` / `tracing::debug!` | log | none |
| `fail` (private) | `(status, message, head_only) -> ProxyError` | Constructor | none | none |
| `error` (private) | `(status, message, head_only) -> Result<Response, ProxyError>` | `Err(fail(..))` | none | as given |
| `body_response` (private) | `(status, headers, body: Option<Vec<u8>>) -> Response` | Builds the axum response; headers were validated by the header builders, so field assignment cannot fail | none | none |

### `serve_proxy` decision order

1. `load_payload` — 404 on unknown/expired token or deleted room.
2. `assert_upstream_allowed(&payload.url)` — 403 on SSRF failure, even for
   synthetic bodies (the anchor is checked).
3. `slide_ttls` — 500 when the store fails.
4. `payload.playlist_body` present → `serve_synthetic_playlist` (never fetched).
5. `fetch_media`:
   * `BlockedRedirect` → 403 `"Forbidden redirect"`.
   * `Upstream` → 502 `"Failed to fetch upstream media"`.
6. Not `HEAD` and the status is stale (`401/403/404/410`) →
   `stale_hook.on_stale_upstream(&payload)` then 409 `upstream_expired`.
7. Status outside `200..300` → log warning, 502.
8. `rewritten_playlist` — HLS bodies are rewritten and served.
9. Otherwise passthrough: status from the upstream, allowlisted headers,
   body omitted for `HEAD`.

```mermaid
sequenceDiagram
  participant C as Client
  participant H as serve_proxy
  participant S as Store
  participant G as SSRF guard
  participant U as Upstream
  participant X as ProxyHls
  C->>H: GET /api/media/proxy/{token}
  H->>S: token_get
  H->>S: room_exists
  H->>G: assert url
  H->>S: token_refresh + by_url_refresh
  alt synthetic playlist
    H-->>C: 200 master body
  else fetch
    H->>U: fetch (manual redirects)
    U-->>H: status, headers, body
    alt stale status
      H->>H: stale hook
      H-->>C: 409 upstream_expired
    else HLS playlist
      H->>X: rewrite_playlist
      X->>S: mint child tokens
      X-->>H: rewritten body
      H-->>C: 200 playlist
    else bytes
      H-->>C: status + allowlisted headers
    end
  end
```

## `proxy/routes.rs`

| Function | Signature | Purpose |
| --- | --- | --- |
| `router` | `<D, T, K, H>(state: ProxyState<D,T,K,H>, map_error: fn(ProxyError) -> Response) -> Router` | Route with identity rate-limit closure |
| `router_with` | `<D, T, K, H, F>(state, apply_rate_limits: F, map_error) -> Router` where `F: FnOnce(Router) -> Router` | Same route with `apply_rate_limits` installed outer to the handler |

Both require `D/T/K/H: Clone + Send + Sync + 'static`. The handler extracts
`Path(token)`, `Method` and `HeaderMap`, reads the `Range` header, and calls
`proxy_handler(&state, &token, method == HEAD, range, map_error)`.

The route is `"/media/proxy/{token}"` registered for `get` and `head`. Rate
limits live in the API crate (IP 240/min, token 120/min); the counters sit
outer to their governors so the innermost rejection wins.

No side effects at construction besides moving state; no errors returned.

## `proxy/hooks.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `HlsRewriteOutcome` | `enum { Passthrough, Rewritten { body: Vec<u8>, content_type: String } }` | Result of the rewrite hook |
| `trait HlsRewrite` | `Clone + Send + Sync`; `fn rewrite_playlist(&self, body: Vec<u8>, content_type: String, target_url: String, payload: ProxyPayload) -> impl Future<Output = HlsRewriteOutcome> + Send` | HLS rewrite seam; production impl `ProxyHls`, tests inject fakes |
| `StaleRefreshHook`, `NoopStaleRefresh` | re-exported from `bakawatch_store::repos::tokens` | Stale-upstream signal; default only records the signal |

No I/O in this file (payload type only).

## `proxy/headers.rs`

Only the listed header set is ever forwarded, so upstream `set-cookie` and
friends never reach browsers. Every proxied response carries
`access-control-allow-origin: *` because `<track>` subtitle fetches are
CORS-gated.

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `DEFAULT_FETCH_UA` | fixed Chrome 120 UA string | Stamped on upstream fetches when the token carries no UA |
| `PASSTHROUGH_HEADERS` (private) | `content-length`, `content-range`, `etag`, `last-modified` | Forwarded verbatim when present |
| `raw_header` (private) | `(&[(String,String)], name) -> Option<&str>` | Case-insensitive lookup |
| `passthrough_headers` | `(upstream: &[(String,String)], range: Option<&str>) -> HeaderMap` | `content-type` (else `application/octet-stream`), `cache-control` (`private, no-store` for ranged, `private, max-age=60, no-transform` for full), `accept-ranges` (upstream or `bytes`), `access-control-allow-origin: *`, plus the passthrough set |
| `playlist_headers` | `(content_type: &str) -> HeaderMap` | `content-type`, `cache-control` (`private, max-age=5, no-transform` when the type contains `mpegurl`, else `private, no-store, no-transform`), `access-control-allow-origin: *` |
| `hls_target_hint` | `(target_url, content_type) -> bool` | True for an mpegurl/m3u8 content type or an `.m3u8` path. For opaque types (empty, `octet-stream`, `text/plain`) true unless the path ends with `.ts`, `.m4s`, `.mp4`, `.webm`, `.aac`, `.m4a` |
| `insert_str` (private) | `(&mut HeaderMap, name, value)` | Insert only when both parse |

No side effects, no errors (invalid values are skipped).

## `proxy/transport.rs`

| Item | Shape | Purpose |
| --- | --- | --- |
| `MAX_REDIRECT_HOPS` (private) | `1` | Max redirects per proxy request |
| `UpstreamRequest` | `{ url, head: bool, user_agent, referer: Option<String>, range: Option<String> }` | One buffered fetch |
| `UpstreamResponse` | `{ status: u16, headers: Vec<(String,String)>, body: Vec<u8> }` | Buffered answer; the transport never follows redirects |
| `UpstreamError` | `enum { Fetch(String) }` | Transport-level failure (DNS, TCP, TLS, timeout) |
| `trait UpstreamTransport` | `Clone + Send + Sync`; `fn fetch(&self, request: UpstreamRequest) -> impl Future<Output = Result<UpstreamResponse, UpstreamError>> + Send` | Injected seam |
| `ReqwestUpstream` | `{ client: reqwest::Client }` | Production transport |
| `FetchedMedia` | `pub(crate) { response: UpstreamResponse, target: String }` | Final hop |
| `FetchFailure` | `pub(crate) enum { Upstream, BlockedRedirect }` | Why a token fetch failed |

| Function | Signature | Purpose | Side effects | Errors |
| --- | --- | --- | --- | --- |
| `ReqwestUpstream::proxy_client` | `() -> Result<reqwest::Client, reqwest::Error>` | `egress_client_builder()` with `redirect(Policy::none())` | TLS init | `reqwest::Error` |
| `ReqwestUpstream::new` | `() -> Result<Self, reqwest::Error>` | Transport over a fresh client | as above | as above |
| `impl UpstreamTransport for ReqwestUpstream::fetch` | `async (&self, request) -> Result<UpstreamResponse, UpstreamError>` | Opens a `proxy.fetch` span with a redacted host, GET/HEAD, UA/Referer/Range headers, buffers headers and body | network | `UpstreamError::Fetch` |
| `log_fetched`, `log_upstream_fetch_failed`, `log_redirect_fetch_failed` (private) | logging helpers | debug / warn | log | none |
| `apply_forwarded_headers` (private) | `(RequestBuilder, &UpstreamRequest) -> RequestBuilder` | Adds UA, optional Referer and Range | none | none |
| `buffer_headers` (private) | `(&HeaderMap) -> Vec<(String,String)>` | Non-UTF-8 values become empty strings | none | none |
| `header_value` | `pub(crate) (headers, name) -> Option<&str>` | First case-insensitive match | none | none |
| `upstream_request` (private) | `(payload, target, head_only, range) -> UpstreamRequest` | Payload UA or `DEFAULT_FETCH_UA`, referer, range | none | none |
| `next_hop` (private) | `<D: DnsLookup>(dns, allow, target, response) -> Result<Option<String>, FetchFailure>` | Only for 3xx with a `Location`; resolves it against `target`; parse failure → `Upstream`; SSRF failure → log + `BlockedRedirect` | DNS lookup | `FetchFailure` |
| `fetch_media` | `pub(crate) async <T: UpstreamTransport, D: DnsLookup>(upstream, dns, allow, payload, head_only, range) -> Result<FetchedMedia, FetchFailure>` | Initial fetch, then at most one redirect hop, each re-checked by `next_hop` | network + DNS per hop | `FetchFailure` |

The proxy transport's client (`ReqwestUpstream::proxy_client`) is not built by
`build_upstream_client`: it sets no connect or total timeout and disables
redirects (`Policy::none()`). reqwest's redirect policy is client-level, and the
shared egress clients follow up to 10 redirects, so a manual single hop with an
SSRF re-check is required here. Proxy handling is identical
(`egress_client_builder`).
