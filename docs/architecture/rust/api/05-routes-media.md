# API routes: health, local media, proxy, thumbnails, OTLP

Modules: `routes/health.rs`, `local.rs`, `local_gate.rs`, `local_range.rs`,
`local_hls.rs`, `media_check.rs`, `proxy.rs`, `thumbnails.rs`, `otlp.rs`.

| Module | Dependencies |
| --- | --- |
| `health.rs` | `axum`, `serde_json`, `bakawatch_schema::http`, `bakawatch_media::ytdlp`, `bakawatch_ratelimit::metrics`, `bakawatch_realtime::hub::RoomHub`, `bakawatch_store` |
| `local.rs` | `axum`, `routes::http_problem` |
| `local_gate.rs` | `axum`, `tower_governor`, `http`, `std::net` |
| `local_range.rs` | `axum`, `bakawatch_media::local::{serve, MAX_AGE_SECS, content_range_value}`, `bakawatch_realtime::hub::RoomHub`, `bakawatch_schema::http::LocalQuery`, `crate::ratelimit_layers`, `local_gate`, `http_problem` |
| `local_hls.rs` | `axum`, `bakawatch_media::local::{hls, serve}`, `bakawatch_schema::http::HlsQuery`, `local_gate`, `local_range`, `http_problem`, `bakawatch_ratelimit::http` |
| `media_check.rs` | `axum`, `serde_json`, `bakawatch_egress::{dns, guard}`, `bakawatch_media::{config, resolve::{check, cors_probe}, ytdlp}`, `bakawatch_ratelimit::metrics`, `bakawatch_schema::http`, `crate::ratelimit_layers`, `http_problem` |
| `proxy.rs` | `axum`, `bakawatch_egress::{dns, guard}`, `bakawatch_media::{config, proxy}`, `bakawatch_ratelimit::metrics`, `bakawatch_realtime::{config, hub::fanout, resolve::stale_refresh}`, `bakawatch_store`, `crate::ratelimit_layers`, `http_problem` |
| `thumbnails.rs` | `axum`, `bakawatch_media::thumbnail`, `http_problem` |
| `otlp.rs` | `axum`, `axum-reverse-proxy`, `rustls`, `bakawatch_telemetry::otlp_headers`, `http_problem`, `crate::ratelimit_layers` |

## `routes/health.rs` — liveness and readiness

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PingFuture` | `type = Pin<Box<dyn Future<Output = bool> + Send + 'static>>` (private) | Boxed Valkey ping. | — |
| `StatisticsFuture` | `type = Pin<Box<dyn Future<Output = Value> + Send + 'static>>` (private) | Boxed yt-dlp statistics snapshot. | — |
| `HealthState` | `#[derive(Clone)] pub struct` | Five `Arc<dyn Fn ...>` closures: ping Valkey, drain flag, yt-dlp metrics, yt-dlp statistics, rate-limit snapshot. `Debug` is implemented manually (`finish_non_exhaustive`). | — |
| `HealthState::live` | `pub fn live(store: &Store, hub: &RoomHub, ytdlp: Option<&YtDlp>) -> Self` | Production state: `Store::is_healthy` ping, `RoomHub::is_draining`, yt-dlp hook counters and `statistics().snapshot()`, an all-zero rate-limit snapshot until `with_rate_metrics`. A missing handle reads as zeroed metrics and `null` statistics. | No I/O at build time; the closures do I/O per request. |
| `HealthState::with_rate_metrics` | `pub fn with_rate_metrics(self, metrics: RateLimitMetrics) -> Self` | Replaces the rate-limit snapshot closure with the shared counters. | None. |
| `HealthState::fake` | `pub fn fake(valkey_up: bool, draining: bool, metrics: YtDlpMetrics, statistics: Value) -> Self` | Canned values for tests. | None. |
| `HealthState::valkey_up` | `async fn valkey_up(&self) -> bool` (private) | Runs the ping closure. | One Valkey `PING`. |
| `HealthState::draining` | `fn draining(&self) -> bool` (private) | Reads the drain closure. | None. |
| `HealthState::metrics` | `fn metrics(&self) -> YtDlpMetrics` (private) | Reads the hook counters. | None. |
| `HealthState::statistics` | `async fn statistics(&self) -> Value` (private) | Awaits the statistics closure. | Reads the yt-dlp statistics tracker. |
| `HealthState::rate_limit` | `fn rate_limit(&self) -> RateLimitSnapshot` (private) | Reads the rejection counters. | None. |
| `metrics_body` | `fn metrics_body(YtDlpMetrics) -> YtDlpMetricsBody` (private) | Renames to camelCase for the body. | None. |
| `health` | `pub async fn health(State(state): State<HealthState>) -> (StatusCode, Json<HealthResponse>)` | `GET /api/health`: `200` when Valkey answers, `503` otherwise; body `{ok, valkey, draining, ytDlp:{metrics,statistics}, rateLimit}` in both cases. | One Valkey ping, statistics read. |
| `ready` | `pub async fn ready(State(state): State<HealthState>) -> (StatusCode, Json<ReadyResponse>)` | `GET /api/ready`: `200` when not draining and Valkey up, else `503`; body `{ok, ready, draining, valkey}`. | One Valkey ping. |
| `router` | `pub fn router(state: HealthState) -> Router` | `/health` GET, `/ready` GET. | None. |

Both paths are exempt from the problem normalizer (`PROBLEM_EXEMPT_PATHS`), so
their `503` bodies stay status reports. No rate limit and no session.

## `routes/local.rs` — upload endpoint (always disabled)

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `local_upload_disabled` | `async fn local_upload_disabled() -> Response` (private) | `POST /api/media/local` → `410` problem code `upload-disabled`. Local media is never uploaded; the provider browser holds the `File` and serves ranges over WS. | None. |
| `router` | `pub fn router() -> Router` | `/media/local` POST. | None. |

## `routes/local_gate.rs` — shared gate pieces for local-file routes

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `MaybePeer` | `pub struct MaybePeer(pub Option<IpAddr>)` | Socket peer extractor that never rejects; `None` makes the range service fail closed with 500. | — |
| `client_address` | `pub fn client_address(client_ip: &ClientIpExtractor, peer: MaybePeer, headers: &HeaderMap) -> Option<IpAddr>` | The client the gate binds and limits on: the peer resolved through the trusted-proxy policy. `None` fails closed. | — |
| `impl FromRequestParts<St> for MaybePeer` | `async fn from_request_parts(parts, _state) -> Result<Self, Infallible>` | Reads the peer through `peer_ip` (`ConnectInfo`). | Infallible. |
| `LocalViewerExtractor` | `#[derive(Clone, Debug, Default)] pub struct` | Governor key extractor keyed on the `uid` query value. | — |
| `impl KeyExtractor for LocalViewerExtractor` | `fn extract<T>(&self, req: &http::Request<T>) -> Result<String, GovernorError>` | First non-empty `uid` query parameter, trimmed; missing/empty → `GovernorError::Other` with 400. | None. |

## `routes/local_range.rs` — `GET`/`HEAD /api/media/local/{id}`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PROVIDER_TIMEOUT` | `pub const Duration = 10s` | How long a provider read may take before 504. | — |
| `LOCAL_VIEWER_PER_MINUTE` | `pub const u32 = 1200` | Per-viewer sustained rate. | — |
| `LOCAL_VIEWER_BURST` | `pub const u32 = 1200` | Per-viewer burst. | — |
| `LOCAL_VIEWER_PER_MINUTE_NZ` | `pub(crate) const NonZeroU32` | Compile-time `nonzero` form, shared with the HLS router. | — |
| `LOCAL_VIEWER_BURST_NZ` | `pub(crate) const NonZeroU32` | Compile-time `nonzero` form. | — |
| `live_range_service` | `pub fn live_range_service(hub: &RoomHub) -> Option<RangeService>` | Builds the range service from the hub: store, fan-out sender, pending chunks, provider registry, `PROVIDER_TIMEOUT`. Always `Some` (the `Option` shape is the mount condition in `app.rs`). | Clones hub handles. |
| `error` | `fn error(status, message, head_only) -> Response` (private) | Problem body for `GET`, bare status for `HEAD`. | None. |
| `serve_local_range` | `pub async fn serve_local_range(state: &RangeService, media_id: &str, vt: Option<&str>, uid: Option<&str>, client_ip: Option<IpAddr>, range: Option<&str>, head_only: bool) -> Response` | Delegates to `bakawatch_media::local::serve::serve`, then renders success or refusal. | May request byte blocks from the provider socket (with timeout), read/write the block cache. |
| `refusal_response` | `pub(crate) fn refusal_response(RangeRefusal, head_only: bool) -> Response` | `InvalidCapability` 403; `ConnectInfoMissing`/`StoreUnavailable` 500; `NotFound`/`NotReady` 404; `OwnerOffline` 410; `RangeNotSatisfiable{size}` 416 + `Content-Range: bytes */{size}`; `ProviderTimeout` 504; `ProviderError` 502. | None. |
| `served_response` | `fn served_response(ServedRange, head_only: bool) -> Response` (private) | `200` (full) or `206` (partial) with `content-type`, `accept-ranges: bytes`, `cache-control: private, max-age=15`, `access-control-allow-origin: *`, `content-length`, and `content-range` for partial. `HEAD` sends no body. A builder failure (corrupt provider content type) → 500 `store_unavailable`. | None. |
| `local_range_handler` | `async fn local_range_handler(State, Path(media_id), Query(LocalQuery), method: Method, headers: HeaderMap, MaybePeer) -> Response` (private) | Reads the `Range` header, resolves the client with `client_address(&state.client_ip, …)`, calls `serve_local_range`, `head_only = method == HEAD`. | As above. |
| `router` | `pub fn router(state: RangeService) -> Router` | `/media/local/{id}` GET + HEAD, layered with the per-viewer limit (1200/min) then the per-IP `proxy_ip_limit` (2400/min, outermost). | Installs governor layers. |

## `routes/local_hls.rs` — HLS playlists

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `error` | `fn error(status, code) -> Response` (private) | Problem body; HLS routes are GET-only. | None. |
| `playlist_response` | `fn playlist_response(text: String) -> Response` (private) | `200 application/vnd.apple.mpegurl`, `cache-control: private, max-age=5`, `access-control-allow-origin: *`, `content-length`. | None. |
| `master_handler` | `async fn master_handler(State(RangeService), Path(media_id), Query(HlsQuery), HeaderMap, MaybePeer) -> Response` (private) | `master_playlist`: one variant per ABR rendition, else a single variant wrapping the parent file. Refusals reuse `local_range::refusal_response(_, false)`. | Reads meta and ABR records; provider gate. |
| `variant_handler` | `async fn variant_handler(State, Path((media_id, variant_id)), Query(HlsQuery), HeaderMap, MaybePeer) -> Response` (private) | `variant_playlist`: VOD, fixed 6 s segments as byte ranges over the range route. `VariantNotFound` 404 `variant_not_found`; `NotReady` 404 `not_ready`; gate refusals as above. | Same. |
| `router` | `pub fn router(state: RangeService) -> axum::Router` | `/media/local/{id}/hls` and `/media/local/{id}/hls/{variantId}` GET, with the same per-viewer + per-IP layers as the range route. | Installs governor layers. |

## `routes/media_check.rs` — `POST /api/media/check`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `CheckResponse` | `type = Response` (private) | Handler result. | — |
| `check_handler<E,T,D>` | `async fn check_handler(State(deps): State<CheckDeps<E,T,D>>, body: String) -> CheckResponse where E: Extractor + Clone + Send + Sync + 'static, T: ProbeTransport + Send + Sync + 'static, D: DnsLookup + Clone + Send + Sync + 'static` (private) | Parses `{url}` (`serde_json`, then `MediaCheckBody`), runs `bakawatch_media::resolve::check::check` with `MEDIA_CHECK_URL_MAX_BYTES` (2048). `200` with `CheckSuccess` or `CheckFailure {playable:false}`; SSRF denials are failures, not 500s. `400 invalid_json` / `400 invalid_url`. | URL resolution: yt-dlp extraction and a CORS probe over the egress client; DNS lookups. No proxy token minting. |
| `router<E,T,D>` | `pub fn router(deps: CheckDeps<E,T,D>) -> Router` | Route over the given deps with a fresh (unshared) rejection counter. | Installs the 10/min per-IP layer. |
| `router_with_metrics<E,T,D>` | `pub fn router_with_metrics(deps: CheckDeps<E,T,D>, metrics: RateLimitMetrics) -> Router` | Same, counting 429s into `metrics`. Counter middleware is outer to the governor. | Installs layers. |
| `ProductionDeps` | `pub type = CheckDeps<YtDlp, ReqwestTransport, SystemDns>` | Production dependency bundle. | — |
| `production_router` | `pub fn production_router(media: &MediaArgs, ytdlp: YtDlp) -> Result<Router, String>` | `router` over production deps with a fresh counter. | Builds the egress client and allowlist; `Err` on bad config. |
| `production_router_with_metrics` | `pub fn production_router_with_metrics(media: &MediaArgs, ytdlp: YtDlp, metrics: RateLimitMetrics) -> Result<Router, String>` | Same, counting into `metrics`. | Builds `AllowList` (Err: `invalid PROXY_ALLOW_PRIVATE_HOSTS`), Jellyfin servers (Err: `invalid media.jellyfin`), `CorsProbe`/`ReqwestTransport` (Err: `media egress client failed`). |

The route is mounted only when a yt-dlp handle exists (`app.rs`).

## `routes/proxy.rs` — media proxy wiring

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `proxy_error_response` | `pub fn proxy_error_response(err: ProxyError) -> Response` | Bare status for `HEAD`, problem body for `GET`; the media crate reports `ProxyError` and never imports this layer. | None. |
| `router` | `pub fn router(store: &Store, media: &MediaArgs, ws_config: &WsConfig, fanout: &Fanout) -> Result<Router, String>` | `router_with_metrics` with a fresh counter. | Builds the allowlist, egress client, stale-refresh hook, HLS rewriter. `Err` on bad allowlist/client. |
| `router_with_metrics` | `pub fn router_with_metrics(store: &Store, media: &MediaArgs, ws_config: &WsConfig, fanout: &Fanout, metrics: RateLimitMetrics) -> Result<Router, String>` | Builds `ProxyState {store, dns: SystemDns, upstream: ReqwestUpstream, stale_hook: StaleRefresh::live, hls: ProxyHls::new, allow}` and calls `bakawatch_media::proxy::router_with`, installing (innermost first) per-token limit + token counter, then per-IP limit + IP counter. | The stale-refresh hook re-resolves expired items and fans `room:snapshot`. Fails on a malformed `PROXY_ALLOW_PRIVATE_HOSTS` or client build. |

The route itself (`/media/proxy/{token}`, GET + HEAD) is created in
`crates/media/src/proxy/routes.rs`; under the `/api` nest it is
`/api/media/proxy/{token}`.

## `routes/thumbnails.rs` — `GET /api/thumbnails/{key}`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `router` | `pub fn router() -> Router` | Route over `ThumbnailCache::shared()`. | None. |
| `router_with_cache` | `pub fn router_with_cache(cache: ThumbnailCache) -> Router` | Same over an explicit cache (tests). | None. |
| `serve_thumbnail` | `async fn serve_thumbnail(State(cache): State<ThumbnailCache>, Path(key): Path<String>) -> Response` (private) | Serves a cached JPEG with `image/jpeg` and `THUMBNAIL_CACHE_CONTROL`; unknown or malformed key → 404 problem. | Reads the disk cache. |

Keys are `sha256(source_url)` hex; only keys present in the cache are served.

## `routes/otlp.rs` — same-origin OTLP proxy

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `OTLP_TRACES_PATH` | `pub const &str = "/api/otlp/v1/traces"` | Forwarded traces path. | — |
| `OTLP_LOGS_PATH` | `pub const &str = "/api/otlp/v1/logs"` | Forwarded logs path. | — |
| `OTLP_BODY_LIMIT_BYTES` | `pub const usize = 256 * 1024` | Body cap; larger bodies get 413. | — |
| `cap_body` | `async fn cap_body(req: Request, next: Next) -> Response` (private) | Buffers the body up to the cap and rebuilds the request; over the cap → `problem_for_status(413)`. | Buffers at most 256 KiB per request. |
| `apply_headers` | `fn apply_headers(target: &mut HeaderMap, headers: &HeaderMap)` (private) | Removes then appends each header, so the proxy's values win over browser-supplied ones. | None. |
| `attach_headers` | `async fn attach_headers(State(headers): State<HeaderMap>, req, next) -> Response` (private) | Middleware attaching one signal's resolved headers. | None. |
| `build_router` | `pub fn build_router(traces_target: String, logs_target: String, traces_headers: HeaderMap, logs_headers: HeaderMap) -> Router` | Two `axum_reverse_proxy::ReverseProxy` routers (one per exact path, one header set each), merged, with `cap_body` and `otlp_ip_limit`. Installs the aws-lc-rs rustls provider (idempotent; second install is ignored). | Outbound HTTPS to the collector on request; installs a process-wide TLS provider. |
| `router` | `pub fn router(endpoint: Option<String>) -> Option<Router>` | Trims the trailing `/`, builds `{base}/v1/traces` and `{base}/v1/logs`, requires both to parse as URIs with an authority; headers from `OTEL_EXPORTER_OTLP_*HEADERS`. `None` when the endpoint is unset, blank or not a valid HTTP base URL. | Reads the process environment for headers. |

Only the two exact paths are forwarded (no path parameter), so no traversal is
possible. Mounted after the origin guard in `src/main.rs`; browsers call it
same-origin.
