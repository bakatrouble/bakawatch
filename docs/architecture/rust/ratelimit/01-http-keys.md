# HTTP layer construction and keys

Modules: `crates/ratelimit/src/lib.rs`, `http.rs`, `keys.rs`.

| Module | Dependencies |
| --- | --- |
| `lib.rs` | `std::num::NonZeroU32` |
| `http.rs` | `std::{num::NonZeroU32, time::Duration}`, `axum`, `governor::middleware::NoOpMiddleware`, `tower_governor` |
| `keys.rs` | `std::net`, `axum::extract::ConnectInfo`, `http`, `ipnet::IpNet`, `tower_governor` |

## `lib.rs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `nonzero` | `pub const fn nonzero(value: u32) -> NonZeroU32` | Compile-time `NonZeroU32` from a documented literal; a zero literal fails the build instead of panicking at runtime. | Panics at compile time in a `const` context (`panic!` arm), never at runtime. |

## `http.rs` — layer builders and quotas

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PROXY_IP_PER_MINUTE` | `pub const u32 = 2400` | Per-IP proxy sustained rate. | — |
| `PROXY_IP_BURST` | `pub const u32 = 2400` | Per-IP burst (one minute of quota). | — |
| `PROXY_TOKEN_PER_MINUTE` | `pub const u32 = 1200` | Per-token sustained rate. | — |
| `PROXY_TOKEN_BURST` | `pub const u32 = 1200` | Per-token burst. | — |
| `MEDIA_CHECK_PER_MINUTE` | `pub const u32 = 10` | Media check sustained rate. | — |
| `MEDIA_CHECK_BURST` | `pub const u32 = 10` | Media check burst. | — |
| `ROOM_CREATE_PER_MINUTE` | `pub const u32 = 120` | Room creation (`POST /api/rooms`) sustained rate, per client IP. | — |
| `ROOM_CREATE_BURST` | `pub const u32 = 60` | Room-create burst. | — |
| `OTLP_IP_PER_MINUTE` | `pub const u32 = 120` | OTLP browser proxy sustained rate. | — |
| `OTLP_IP_BURST` | `pub const u32 = 120` | OTLP burst. | — |
| `PLAYLIST_PREVIEW_PER_MINUTE` | `pub const u32 = 30` | Playlist preview sustained rate (a chosen default, not a specified number). | — |
| `PLAYLIST_PREVIEW_BURST` | `pub const u32 = 30` | Playlist preview burst. | — |
| `KeyedRateLimitLayer<K>` | `pub type = GovernorLayer<K, NoOpMiddleware, Body>` | Concrete layer type: extractor `K`, no-op middleware, axum `Body`. | — |
| `keyed_limit<K: KeyExtractor>` | `pub fn keyed_limit(per_minute: u32, burst: u32, extractor: K, on_denied: impl Fn(GovernorError) -> Response + Send + Sync + 'static) -> Option<KeyedRateLimitLayer<K>>` | `None` when `per_minute == 0` (`60s.checked_div`) or `burst == 0`; the caller must refuse startup rather than install no limit. Otherwise builds `GovernorConfigBuilder` with `period = 60s / per_minute`, `burst_size`, and sets `on_denied` as the error handler. | Allocates the limiter state. |
| `keyed_limit_nonzero<K: KeyExtractor>` | `pub fn keyed_limit_nonzero(per_minute: NonZeroU32, burst: NonZeroU32, extractor: K, on_denied: ...) -> KeyedRateLimitLayer<K>` | Same from proven-nonzero quotas. The `finish()` `None` arm is dead by construction; it logs an error and calls `std::process::exit(1)` instead of running unlimited. | May exit the process on an impossible configuration. |

Requests whose key cannot be extracted are denied by the layer: missing socket
info maps to 500 (server wiring fault), malformed key material to 400 (client
fault).

## `keys.rs` — keys and extractors

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ClientIpExtractor` | `#[derive(Clone, Debug, Default)] pub struct { trusted_proxies: Vec<IpNet> }` | Client-IP extractor for the per-IP limits. | — |
| `ClientIpExtractor::new` | `pub fn new() -> Self` | Trusts no proxy: always the socket peer address. | None. |
| `ClientIpExtractor::with_trusted_proxies` | `pub fn with_trusted_proxies(proxies: Vec<IpNet>) -> Self` | Enables `X-Forwarded-For` only for peers inside `proxies`. | None. |
| `impl KeyExtractor for ClientIpExtractor` | `type Key = IpAddr; fn extract<T>(&self, req: &Request<T>) -> Result<IpAddr, GovernorError>` | Peer address from `ConnectInfo<SocketAddr>`; missing → `UnableToExtractKey` (500). A trusted peer requires the leftmost `X-Forwarded-For` entry; absent/unparseable → 400 `Other`. | None. |
| `bad_key` | `fn bad_key() -> GovernorError` (private) | `Other { code: 400, msg: None, headers: None }`. | None. |
| `forwarded_client_ip` | `fn forwarded_client_ip<T>(req: &Request<T>) -> Option<IpAddr>` (private) | Leftmost `X-Forwarded-For` entry, parsed. | None. |
| `ProxyTokenExtractor` | `#[derive(Clone, Debug, Default)] pub struct` | Per-token key: the first path segment after `/media/proxy/`. | — |
| `impl KeyExtractor for ProxyTokenExtractor` | `type Key = String` | Anything that does not look like `/media/proxy/{token}` → 400 (fail closed). | None. |
| `SessionUserExtractor` | `#[derive(Clone, Debug)] pub struct { cookie_name: String }` | Per-user key from a named cookie. | — |
| `SessionUserExtractor::new` | `pub fn new(cookie_name: impl Into<String>) -> Self` | Constructor. | None. |
| `impl KeyExtractor for SessionUserExtractor` | `type Key = String` | Scans every `Cookie` header, splits on `;`, matches `name=value`; missing/empty → 400. The value is the raw cookie (the session id). | None. |

`ProxyTokenExtractor` keys on the path **inside** the `/api` nest; the public
path is `/api/media/proxy/{token}`.
