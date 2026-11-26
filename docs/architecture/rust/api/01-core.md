# API core: router assembly, config, session, rate-limit layers

Modules: `crates/api/src/lib.rs`, `app.rs`, `config.rs`, `session.rs`,
`ws_config.rs`, `ratelimit_layers.rs`.

## `lib.rs`

Module declarations only: `app`, `config`, `ratelimit_layers`, `routes`,
`session`, `ws_config`. No items.

| Module | Dependencies |
| --- | --- |
| `app.rs` | `axum`, `crate::config`, `crate::routes` (16 submodules), `routes::http_problem`, `crate::session`, `bakawatch_auth::{config, session::store}`, `bakawatch_ratelimit::metrics`, `bakawatch_realtime::{config, hub}`, `bakawatch_store` |
| `config.rs` | `serde`, `bakawatch_auth::config::AuthArgs`, `bakawatch_media::config::MediaArgs` |
| `session.rs` | `tower_sessions`, `bakawatch_auth::session::{SESSION_TTL_DAYS, store::ValkeySessionStore}`, `bakawatch_store`, `time` |
| `ws_config.rs` | `bakawatch_auth::config`, `bakawatch_media::config`, `bakawatch_realtime::config`, `bakawatch_store::config` |
| `routes/mod.rs` | none (module list) |
| `ratelimit_layers.rs` | `tower_governor`, `bakawatch_ratelimit::{http, keys, nonzero}`, `routes::http_problem` |

The module doc names a `login_throttle` module that does not exist in this
crate (throttling is in `crates/auth/src/throttle.rs`).

## `app.rs` — router assembly

Purpose: build the `/api` nest and wrap the API + WS surface in the origin
guard and the problem normalizer.

Dependencies: `axum`, all `routes` submodules, `session_layer`,
`bakawatch_auth::config::AuthArgs`, `bakawatch_auth::session::store::ValkeySessionStore`,
`bakawatch_ratelimit::metrics::RateLimitMetrics`, `bakawatch_realtime::config::WsConfig`,
`bakawatch_realtime::hub::RoomHub`, `bakawatch_store::Store`.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `api_not_found` | `async fn api_not_found() -> axum::response::Response` | The `/api` nest's fallback: a `404` problem body. | None. |
| `auth_group` | `fn auth_group(api: &ApiArgs, auth_args: &AuthArgs, ws_config: &WsConfig, store: &Store, hub: &RoomHub) -> Router` (private) | Builds the nine session-gated router groups (`auth`, `me`, `my_rooms`, `account_routes`, `oidc_routes`, `rooms`, `playlist`, `admin`, `admin_rooms`), each with its own state, merges them and applies `session_layer` to the merged group only. | Clones `Store`, builds `ValkeySessionStore`, `OidcConfig`, room/playlist state with `RoomHub`. No I/O. |
| `build_api_router` | `pub fn build_api_router(config: &ApiConfig, ws_config: &WsConfig, store: &Store, ytdlp: Option<bakawatch_media::ytdlp::YtDlp>, hub: &RoomHub, rate_metrics: &RateLimitMetrics, docs: Router) -> Result<Router, String>` | Assembles the nest: health + docs + proxy + thumbnails + local upload; media check only when a yt-dlp handle exists; local range + HLS only when `local_range::live_range_service(hub)` returns `Some`; then the session-gated group; then the `/api` 404 fallback. Nests everything under `/api`. | Builds the proxy router (fails on bad config), builds a media-check router (fails on bad allowlist/Jellyfin config/client build). Returns `Err(String)` prefixed `media proxy disabled:` / `media check disabled:` for the caller to log and exit. |
| `surface` | `pub fn surface(api: &ApiArgs, router: Router) -> Router` | Wraps the API+WS router in the origin guard, then in the problem normalizer (normalizer outermost so guard answers are normalized). | Logs once whether the origin guard is on (`OriginGuard::from_public_domain`). |

Ratchet details:

- The `/api` fallback returns a problem body for unknown paths.
- `surface` does not include the SPA or OTLP router; the binary merges those
  after this call (`src/main.rs::build_app`).

## `config.rs`

Purpose: the API-owned settings and the bundle handed to `build_api_router`.

| Item | Kind | Fields / purpose |
| --- | --- | --- |
| `ApiArgs` | `#[derive(Debug, Clone, Default, Deserialize)] #[serde(default)] pub struct` | `public_domain: Option<String>` (public origin for CORS/CSP/Secure cookie; unset = localhost dev), `embed_frame_ancestors: Option<String>` (extra embed origins, space-separated), `trusted_proxies: Vec<String>` (CIDRs whose `X-Forwarded-For` is trusted; empty = none). `ApiArgs::client_ip() -> Result<ClientIpExtractor, String>` builds the resolver. |
| `ApiConfig` | `#[derive(Debug, Clone)] pub struct` | `api: ApiArgs`, `auth: AuthArgs`, `media: MediaArgs` — the three owning arg groups `build_api_router` reads. |

No functions. No side effects.

## `session.rs` — cookie layer and session store wiring

Purpose: the `bakawatch_session` cookie and the `ValkeySessionStore` behind it.
The login procedures live in `bakawatch-auth`.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `SESSION_COOKIE_NAME` | `pub const &str = "bakawatch_session"` | Cookie name; also the OpenAPI security-scheme name. | — |
| `cookie_secure` | `pub fn cookie_secure(public_domain: Option<&str>) -> bool` | `Secure` flag decision. Unset/blank → `false`; value with `://` → `true` only for `https`; schemeless value (production host) → `true`. | None. |
| `session_layer` | `pub fn session_layer(store: &Store, public_domain: Option<&str>) -> SessionManagerLayer<ValkeySessionStore>` | Builds the `tower-sessions` layer: `HttpOnly`, `SameSite=Lax`, `Secure` per `cookie_secure`, sliding expiry of `SESSION_TTL_DAYS` (30) via `Expiry::OnInactivity`. | Clones the store into a new `ValkeySessionStore`. |

## `ws_config.rs` — owning args → engine config

Purpose: fill the realtime-owned `WsConfig` from already-parsed args. The engine
and socket transport never read the environment.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ws_config` | `pub fn ws_config(auth: &AuthArgs, realtime: &RealtimeArgs, media: &MediaArgs, store: &StoreArgs) -> WsConfig` | Copies `allow_anonymous`, `youtube_iframe_default`, `room_playlist_limit`, `room_action_log_limit`, `playlist_import_max_items`, `resolve_queue_delay_ms`, `ytdlp_timeout_ms`, the normalized private-host allowlist, the parsed Jellyfin servers (`unwrap_or_default`, startup validation already rejected a bad list), the trimmed non-empty SponsorBlock base URL, and `media.ytdlp_config(store.valkey_url.clone())`. | Builds a `YtDlpConfig` (may allocate the Valkey URL clone). No I/O. |

## `routes/mod.rs`

Module list only: `account_delete`, `account_display`, `account_routes`,
`admin`, `admin_rooms`, `auth`, `health`, `http_problem`, `local`,
`local_gate`, `local_hls`, `local_range`, `me`, `media_check`, `my_rooms`,
`oidc_link`, `oidc_routes`, `origin_guard`, `otlp`, `playlist`,
`playlist_access`, `proxy`, `rooms`, `thumbnails`, plus
`pub use health::HealthState;`. No other items.

## `ratelimit_layers.rs` — governor constructors and denial mapping

Purpose: pass `governor_problem` as the denial handler for the named constructors
built in `bakawatch-ratelimit`.

Dependencies: `tower_governor::GovernorError`,
`bakawatch_ratelimit::{http, keys, nonzero}`,
`routes::http_problem::{problem_response, problem_response_with_headers, status_code}`.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `governor_problem` | `pub fn governor_problem(error: GovernorError) -> Response` | Maps a governor denial: `TooManyRequests` → 429 problem with the limiter's headers and detail `Too Many Requests! Wait for {wait_time}s`; `UnableToExtractKey` → 500 `rate_limit_key_unavailable`; `Other` → the given status with `status_code(code)` and the given message/headers. | Builds a response only. |
| `proxy_ip_limit` | `pub fn proxy_ip_limit(client_ip: ClientIpExtractor) -> KeyedRateLimitLayer<ClientIpExtractor>` | Per-IP proxy limit, `PROXY_IP_PER_MINUTE`/`PROXY_IP_BURST` (2400/2400). | Compile-time `nonzero` consts. |
| `proxy_token_limit` | `pub fn proxy_token_limit() -> KeyedRateLimitLayer<ProxyTokenExtractor>` | Per-token proxy limit (1200/min, burst 1200). | — |
| `media_check_limit` | `pub fn media_check_limit(client_ip: ClientIpExtractor) -> KeyedRateLimitLayer<ClientIpExtractor>` | Per-IP media check, 10/min (burst 10). | — |
| `otlp_ip_limit` | `pub fn otlp_ip_limit(client_ip: ClientIpExtractor) -> KeyedRateLimitLayer<ClientIpExtractor>` | Per-IP OTLP browser proxy, 120/min (burst 120). | — |
| `playlist_preview_limit` | `pub fn playlist_preview_limit(session_cookie_name: &str) -> KeyedRateLimitLayer<SessionUserExtractor>` | Per-user playlist preview, 30/min (burst 30), keyed on a session cookie value. | Not installed on any route in this tree (only defined here). |

Doc-comment numbers in this file (`2400/min (10x the 240/min baseline)`,
`1200/min (10x)`) and the ones in `crates/ratelimit/src/metrics.rs`
(`240/min`, `120/min`) disagree with each other; the compiled constants in
`crates/ratelimit/src/http.rs` are 2400 and 1200.
