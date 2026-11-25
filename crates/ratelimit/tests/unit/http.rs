use std::num::NonZeroU32;

use tower_governor::GovernorError;

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::response::Response;
use http::{Request, StatusCode};
use tower::{Layer, ServiceExt};

use bakawatch_ratelimit::http::*;
use bakawatch_ratelimit::keys::{ClientIpExtractor, ProxyTokenExtractor, SessionUserExtractor};
use bakawatch_ratelimit::nonzero;

// By-value is dictated by `GovernorLayer::error_handler`, not a choice.
#[allow(
    clippy::needless_pass_by_value,
    reason = "test helper mirrors the by-value signature of the tower_governor callback"
)]
fn test_denial(error: GovernorError) -> Response {
    let status = match error {
        GovernorError::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
        GovernorError::UnableToExtractKey => StatusCode::INTERNAL_SERVER_ERROR,
        GovernorError::Other { code, .. } => code,
    };
    let mut res = Response::new(Body::empty());
    *res.status_mut() = status;
    res
}

fn media_check_layer() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(MEDIA_CHECK_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(MEDIA_CHECK_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ClientIpExtractor::new(), test_denial)
}

fn proxy_ip_layer() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PROXY_IP_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PROXY_IP_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ClientIpExtractor::new(), test_denial)
}

fn proxy_token_layer() -> KeyedRateLimitLayer<ProxyTokenExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PROXY_TOKEN_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PROXY_TOKEN_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ProxyTokenExtractor, test_denial)
}

fn playlist_preview_layer(cookie: &str) -> KeyedRateLimitLayer<SessionUserExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PLAYLIST_PREVIEW_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PLAYLIST_PREVIEW_BURST);
    keyed_limit_nonzero(
        PER_MINUTE,
        BURST,
        SessionUserExtractor::new(cookie),
        test_denial,
    )
}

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
        keyed_limit(0, 10, ClientIpExtractor::new(), test_denial).is_none(),
        "zero rate must not build"
    );
    assert!(
        keyed_limit(10, 0, ClientIpExtractor::new(), test_denial).is_none(),
        "zero burst must not build"
    );
}

#[tokio::test]
async fn media_check_allows_burst_then_denies() {
    let layer = media_check_layer();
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
    let layer = media_check_layer();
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
    let layer = media_check_layer();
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
    let svc = proxy_token_layer().layer(tower::service_fn(|_req: Request<Body>| async {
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
        playlist_preview_layer("sid").layer(tower::service_fn(|_req: Request<Body>| async {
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
    let path = "/media/proxy/tok-1";
    let svc = proxy_ip_layer().layer(tower::service_fn(|_req: Request<Body>| async {
        Ok::<_, Infallible>(Response::new(Body::empty()))
    }));
    let mut req = Request::builder().uri(path).body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(local_ip(31), 4433)));
    assert_eq!(status_of(svc, req).await, StatusCode::OK);

    let svc = proxy_token_layer().layer(tower::service_fn(|_req: Request<Body>| async {
        Ok::<_, Infallible>(Response::new(Body::empty()))
    }));
    let mut req = Request::builder().uri(path).body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(local_ip(31), 4433)));
    assert_eq!(status_of(svc, req).await, StatusCode::OK);
    let layer = playlist_preview_layer("sid");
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
