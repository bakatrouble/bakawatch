//! HTTP rate-limit layers.
//!
//! [`keyed_limit`] builds a `tower-governor` [`GovernorLayer`] for a
//! per-minute quota; the named constructors live in `bakawatch-api`
//! (`ratelimit_layers`), which passes its denial-to-response handler in.
//! Login throttling is a plain function the auth handler calls: a body key
//! (username) is awkward in a layer.

use std::num::NonZeroU32;
use std::time::Duration;

use axum::body::Body;
use axum::response::Response;
use governor::middleware::NoOpMiddleware;
use tower_governor::{
    GovernorError, GovernorLayer, governor::GovernorConfigBuilder, key_extractor::KeyExtractor,
};

/// Sustained rate for `GET/HEAD /api/media/proxy/[token]`, per client IP.
pub const PROXY_IP_PER_MINUTE: u32 = 2400;
/// Burst for the proxy per-IP limit (one minute of quota).
pub const PROXY_IP_BURST: u32 = 2400;
/// Sustained rate for the proxy route, per token.
pub const PROXY_TOKEN_PER_MINUTE: u32 = 1200;
/// Burst for the proxy per-token limit (one minute of quota).
pub const PROXY_TOKEN_BURST: u32 = 1200;
/// Sustained rate for `POST /api/media/check`, per client IP.
pub const MEDIA_CHECK_PER_MINUTE: u32 = 10;
/// Burst for the media-check limit (one minute of quota).
pub const MEDIA_CHECK_BURST: u32 = 10;
/// Sustained rate for `POST /api/otlp/v1/*` (browser telemetry), per client IP.
pub const OTLP_IP_PER_MINUTE: u32 = 120;
/// Burst for the OTLP proxy per-IP limit (one minute of quota).
pub const OTLP_IP_BURST: u32 = 120;
/// Sustained rate for `POST /api/rooms` (room creation), per client IP. Shared
/// by every client behind one address, so it is well above the media-check
/// rate: a creation is cheap (one claim and one row), a burst is not.
pub const ROOM_CREATE_PER_MINUTE: u32 = 120;
/// Burst for the room-create limit (half a minute of quota).
pub const ROOM_CREATE_BURST: u32 = 60;
/// Sustained rate for playlist preview, per user. No number is specified;
/// 30/min is a chosen default, documented here so it can be tuned.
pub const PLAYLIST_PREVIEW_PER_MINUTE: u32 = 30;
/// Burst for the playlist-preview limit (one minute of quota).
pub const PLAYLIST_PREVIEW_BURST: u32 = 30;

/// Concrete layer type returned by [`keyed_limit`] and the named
/// constructors: key extractor `K`, default (no-op) middleware, and axum
/// responses. The denial handler (429/400/500 responses) is passed in by the
/// caller (in `bakawatch-api` it builds problem responses); without it the
/// layer would fall back to `tower-governor`'s `axum` feature conversion.
pub type KeyedRateLimitLayer<K> = GovernorLayer<K, NoOpMiddleware, Body>;

/// Build a fail-closed keyed `tower-governor` layer.
///
/// `per_minute` is the sustained rate (one cell per `60/per_minute` seconds),
/// `burst` the bucket capacity. Returns `None` when either is zero; the
/// caller must not install a layer then (no layer means no limit, so a
/// `None` must fail startup, not silently run unlimited). Requests whose key
/// cannot be extracted are denied by the layer: missing socket info maps to
/// 500 (server wiring fault), malformed key material to 400 (client fault).
/// `on_denied` maps the denial to the response (the API layer builds a
/// problem response there).
pub fn keyed_limit<K>(
    per_minute: u32,
    burst: u32,
    extractor: K,
    on_denied: impl Fn(GovernorError) -> Response + Send + Sync + 'static,
) -> Option<KeyedRateLimitLayer<K>>
where
    K: KeyExtractor,
{
    let period = Duration::from_secs(60).checked_div(per_minute)?;
    if burst == 0 {
        return None;
    }
    let mut config = GovernorConfigBuilder::default().key_extractor(extractor);
    config.period(period);
    config.burst_size(burst);
    config
        .finish()
        .map(|config| GovernorLayer::new(config).error_handler(on_denied))
}

/// Build a fail-closed keyed layer from proven-nonzero quotas.
///
/// `per_minute`/`burst` are `NonZeroU32` constants (each caller builds
/// them with [`nonzero`](crate::nonzero) from a documented literal, so a
/// zero literal fails compilation): `GovernorConfigBuilder::finish` returns
/// `None` only for a zero burst or period, and dividing 60s by any `N >= 1`
/// leaves a nonzero period, so the `None` arm is dead by construction. It
/// fails the server startup loudly (matching the documented fail-closed
/// rule) instead of panicking. `on_denied` maps the denial to the response.
pub fn keyed_limit_nonzero<K>(
    per_minute: NonZeroU32,
    burst: NonZeroU32,
    extractor: K,
    on_denied: impl Fn(GovernorError) -> Response + Send + Sync + 'static,
) -> KeyedRateLimitLayer<K>
where
    K: KeyExtractor,
{
    let period = Duration::from_secs(60) / per_minute.get();
    let mut config = GovernorConfigBuilder::default().key_extractor(extractor);
    config.period(period);
    config.burst_size(burst.get());
    if let Some(config) = config.finish() {
        GovernorLayer::new(config).error_handler(on_denied)
    } else {
        tracing::error!("rate-limit layer failed for nonzero quotas; refusing to run unlimited");
        std::process::exit(1);
    }
}
