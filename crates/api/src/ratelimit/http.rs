//! HTTP rate-limit layers (PLAN §2.7).
//!
//! [`keyed_limit`] builds a `tower-governor` [`GovernorLayer`] for a
//! per-minute quota; the four named constructors below pin the documented
//! numbers. Login throttling lives in [`crate::ratelimit::throttle`]: a body
//! key (username) is awkward in a layer, so it is a plain function the auth
//! handler calls.

use std::num::NonZeroU32;
use std::time::Duration;

use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use governor::middleware::NoOpMiddleware;
use tower_governor::{
    GovernorError, GovernorLayer, governor::GovernorConfigBuilder, key_extractor::KeyExtractor,
};

use super::nonzero;

use crate::ratelimit::keys::{ClientIpExtractor, ProxyTokenExtractor, SessionUserExtractor};
use crate::routes::rest::http_problem::{
    problem_response, problem_response_with_headers, status_code,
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
/// Sustained rate for playlist preview, per user. PLAN §2.7 gives no number;
/// 30/min is a chosen default, documented here so it can be tuned.
pub const PLAYLIST_PREVIEW_PER_MINUTE: u32 = 30;
/// Burst for the playlist-preview limit (one minute of quota).
pub const PLAYLIST_PREVIEW_BURST: u32 = 30;

/// Concrete layer type returned by [`keyed_limit`] and the named
/// constructors: key extractor `K`, default (no-op) middleware, and axum
/// responses. The `From<GovernorError> for Response<Body>` conversion (denials
/// become 429/400 responses) comes from `tower-governor`'s `axum` feature.
pub type KeyedRateLimitLayer<K> = GovernorLayer<K, NoOpMiddleware, Body>;

/// Problem response for a `tower-governor` denial. Keeps the limiter's
/// headers (`Retry-After` and friends) and the `retry-after` wait in the
/// detail. Codes: `too_many_requests` (429), `rate_limit_key_unavailable`
/// (500, no peer address), and the status-derived code for key errors (400).
#[must_use]
pub fn governor_problem(error: GovernorError) -> Response {
    match error {
        GovernorError::TooManyRequests { wait_time, headers } => problem_response_with_headers(
            StatusCode::TOO_MANY_REQUESTS,
            &status_code(StatusCode::TOO_MANY_REQUESTS),
            Some(&format!("Too Many Requests! Wait for {wait_time}s")),
            &headers.unwrap_or_default(),
        ),
        GovernorError::UnableToExtractKey => problem_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "rate_limit_key_unavailable",
            Some("Unable To Extract Key!"),
        ),
        GovernorError::Other { code, msg, headers } => problem_response_with_headers(
            code,
            &status_code(code),
            msg.as_deref(),
            &headers.unwrap_or_default(),
        ),
    }
}

/// Build a fail-closed keyed `tower-governor` layer.
///
/// `per_minute` is the sustained rate (one cell per `60/per_minute` seconds),
/// `burst` the bucket capacity. Returns `None` when either is zero; the
/// caller must not install a layer then (no layer means no limit, so a
/// `None` must fail startup, not silently run unlimited). Requests whose key
/// cannot be extracted are denied by the layer: missing socket info maps to
/// 500 (server wiring fault), malformed key material to 400 (client fault).
pub fn keyed_limit<K>(per_minute: u32, burst: u32, extractor: K) -> Option<KeyedRateLimitLayer<K>>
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
        .map(|config| GovernorLayer::new(config).error_handler(governor_problem))
}

/// Build a fail-closed keyed layer from proven-nonzero quotas.
/// (crate-visible so the local-file routers pin the same consts.)
///
/// `per_minute`/`burst` are `NonZeroU32` constants (each constructor builds
/// them with [`nonzero`](super::nonzero) from a documented literal, so a
/// zero literal fails compilation): `GovernorConfigBuilder::finish` returns
/// `None` only for a zero burst or period, and dividing 60s by any `N >= 1`
/// leaves a nonzero period, so the `None` arm is dead by construction. It
/// fails the server startup loudly (matching the documented fail-closed
/// rule) instead of panicking.
pub(crate) fn keyed_limit_nonzero<K>(
    per_minute: NonZeroU32,
    burst: NonZeroU32,
    extractor: K,
) -> KeyedRateLimitLayer<K>
where
    K: KeyExtractor,
{
    let period = Duration::from_secs(60) / per_minute.get();
    let mut config = GovernorConfigBuilder::default().key_extractor(extractor);
    config.period(period);
    config.burst_size(burst.get());
    if let Some(config) = config.finish() {
        GovernorLayer::new(config).error_handler(governor_problem)
    } else {
        tracing::error!("rate-limit layer failed for nonzero quotas; refusing to run unlimited");
        std::process::exit(1);
    }
}

/// Proxy per-IP limit: 2400/min (10x PLAN §2.7 240/min) (PLAN §2.7).
#[must_use]
pub fn proxy_ip_limit() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PROXY_IP_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PROXY_IP_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ClientIpExtractor::new())
}

/// Proxy per-token limit: 1200/min (10x) (PLAN §2.7).
#[must_use]
pub fn proxy_token_limit() -> KeyedRateLimitLayer<ProxyTokenExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PROXY_TOKEN_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PROXY_TOKEN_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ProxyTokenExtractor)
}

/// Media-check limit: 10/min per IP (PLAN §2.7).
#[must_use]
pub fn media_check_limit() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(MEDIA_CHECK_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(MEDIA_CHECK_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ClientIpExtractor::new())
}

/// OTLP browser proxy limit: 120/min per IP (browsers flush every few
/// seconds per tab; same order as the media-proxy token limit).
#[must_use]
pub fn otlp_ip_limit() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(OTLP_IP_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(OTLP_IP_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ClientIpExtractor::new())
}

/// Playlist-preview limit: 30/min per user (PLAN §2.7; number chosen here).
#[must_use]
pub fn playlist_preview_limit(
    session_cookie_name: &str,
) -> KeyedRateLimitLayer<SessionUserExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PLAYLIST_PREVIEW_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PLAYLIST_PREVIEW_BURST);
    keyed_limit_nonzero(
        PER_MINUTE,
        BURST,
        SessionUserExtractor::new(session_cookie_name),
    )
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::response::Response;
    use http::{Request, StatusCode};
    use tower::{Layer, ServiceExt};

    use super::*;

    fn ip_request(ip: IpAddr) -> Request<Body> {
        let mut req = Request::builder()
            .uri("/api/media/check")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(ip, 4433)));
        req
    }

    fn local_ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 168, 7, last))
    }

    async fn status_of<S>(svc: S, req: Request<Body>) -> StatusCode
    where
        S: tower::Service<Request<Body>, Response = Response, Error = Infallible>,
    {
        svc.oneshot(req).await.unwrap().status()
    }

    #[test]
    fn keyed_limit_rejects_zero_rate_or_burst() {
        assert!(
            keyed_limit(0, 10, ClientIpExtractor::new()).is_none(),
            "zero rate must not build"
        );
        assert!(
            keyed_limit(10, 0, ClientIpExtractor::new()).is_none(),
            "zero burst must not build"
        );
    }

    #[tokio::test]
    async fn media_check_allows_burst_then_denies() {
        let layer = media_check_limit();
        for _ in 0..MEDIA_CHECK_BURST {
            let svc = layer
                .clone()
                .layer(tower::service_fn(|_req: Request<Body>| async {
                    Ok::<_, Infallible>(Response::new(Body::empty()))
                }));
            assert_eq!(
                status_of(svc, ip_request(local_ip(11))).await,
                StatusCode::OK
            );
        }
        let svc = layer.layer(tower::service_fn(|_req: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        assert_eq!(
            status_of(svc, ip_request(local_ip(11))).await,
            StatusCode::TOO_MANY_REQUESTS
        );
    }

    #[tokio::test]
    async fn limits_are_per_key() {
        let layer = media_check_limit();
        for _ in 0..MEDIA_CHECK_BURST {
            let svc = layer
                .clone()
                .layer(tower::service_fn(|_req: Request<Body>| async {
                    Ok::<_, Infallible>(Response::new(Body::empty()))
                }));
            assert_eq!(
                status_of(svc, ip_request(local_ip(21))).await,
                StatusCode::OK
            );
        }
        // A different IP still has its full burst: keys do not share buckets.
        let svc = layer.layer(tower::service_fn(|_req: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        assert_eq!(
            status_of(svc, ip_request(local_ip(22))).await,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn unkeyed_requests_are_denied() {
        let layer = media_check_limit();
        let svc = layer.layer(tower::service_fn(|_req: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        // No socket info in extensions: server wiring fault -> 500, denied.
        let req = Request::builder()
            .uri("/api/media/check")
            .body(Body::empty())
            .unwrap();
        let status = status_of(svc, req).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn malformed_keys_are_denied_with_400() {
        // Wrong path for the token extractor: client fault -> 400, denied.
        let svc = proxy_token_limit().layer(tower::service_fn(|_req: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        let mut req = Request::builder()
            .uri("/api/media/check")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(local_ip(41), 4433)));
        assert_eq!(status_of(svc, req).await, StatusCode::BAD_REQUEST);

        // Missing session cookie: client fault -> 400, denied.
        let svc =
            playlist_preview_limit("sid").layer(tower::service_fn(|_req: Request<Body>| async {
                Ok::<_, Infallible>(Response::new(Body::empty()))
            }));
        let req = Request::builder()
            .uri("/api/playlist/preview")
            .body(Body::empty())
            .unwrap();
        assert_eq!(status_of(svc, req).await, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn proxy_constructors_serve_one_request() {
        let path = "/api/media/proxy/tok-1";
        let svc = proxy_ip_limit().layer(tower::service_fn(|_req: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        let mut req = Request::builder().uri(path).body(Body::empty()).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(local_ip(31), 4433)));
        assert_eq!(status_of(svc, req).await, StatusCode::OK);

        let svc = proxy_token_limit().layer(tower::service_fn(|_req: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        let mut req = Request::builder().uri(path).body(Body::empty()).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(local_ip(31), 4433)));
        assert_eq!(status_of(svc, req).await, StatusCode::OK);
        let layer = playlist_preview_limit("sid");
        let svc = layer.layer(tower::service_fn(|_req: Request<Body>| async {
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }));
        let mut req = Request::builder()
            .uri("/api/playlist/preview")
            .body(Body::empty())
            .unwrap();
        req.headers_mut()
            .insert("cookie", "sid=user-1".parse().unwrap());
        assert_eq!(status_of(svc, req).await, StatusCode::OK);
    }
}
