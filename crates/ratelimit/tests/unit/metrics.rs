use http::StatusCode;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::body::Body;
use axum::extract::ConnectInfo;
use http::Request as HttpRequest;
use serde_json::json;
use tower::ServiceExt as _;

use bakawatch_ratelimit::http::{
    MEDIA_CHECK_BURST, MEDIA_CHECK_PER_MINUTE, keyed_limit, keyed_limit_nonzero,
};
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_ratelimit::metrics::*;
use bakawatch_ratelimit::nonzero;

fn ip_request(ip: IpAddr) -> HttpRequest<Body> {
    let mut req = HttpRequest::builder()
        .method("POST")
        .uri("/api/media/check")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(ip, 4433)));
    req
}

fn local_ip(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(192, 168, 9, last))
}

fn counted_route(metrics: &RateLimitMetrics, name: &'static str) -> axum::Router {
    axum::Router::new()
        .route(
            "/api/media/check",
            axum::routing::post(|| async { "ok" }).get(|| async { "ok" }),
        )
        .layer(media_check_layer())
        .layer(axum::middleware::from_fn_with_state(
            RejectionCounter::new(metrics.clone(), name),
            count_rejections,
        ))
}

// By-value is dictated by `GovernorLayer::error_handler`, not a choice.
#[allow(
    clippy::needless_pass_by_value,
    reason = "test helper mirrors the by-value signature of the tower_governor callback"
)]
fn test_denial(error: tower_governor::GovernorError) -> axum::response::Response {
    use axum::body::Body as AxumBody;
    let status = match error {
        tower_governor::GovernorError::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
        tower_governor::GovernorError::UnableToExtractKey => StatusCode::INTERNAL_SERVER_ERROR,
        tower_governor::GovernorError::Other { code, .. } => code,
    };
    let mut res = axum::response::Response::new(AxumBody::empty());
    *res.status_mut() = status;
    res
}

fn media_check_layer() -> bakawatch_ratelimit::http::KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: std::num::NonZeroU32 = nonzero(MEDIA_CHECK_PER_MINUTE);
    const BURST: std::num::NonZeroU32 = nonzero(MEDIA_CHECK_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ClientIpExtractor::new(), test_denial)
}

#[tokio::test]
async fn counter_increments_on_a_429() {
    let metrics = RateLimitMetrics::new();
    let app = counted_route(&metrics, MEDIA_CHECK);
    for _ in 0..MEDIA_CHECK_BURST {
        let res = app.clone().oneshot(ip_request(local_ip(51))).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
    assert_eq!(metrics.rejected(MEDIA_CHECK), 0);
    let res = app.oneshot(ip_request(local_ip(51))).await.unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(metrics.rejected(MEDIA_CHECK), 1);
    // Other limits are untouched.
    assert_eq!(metrics.rejected(PROXY_IP), 0);
}

#[tokio::test]
async fn stacked_counters_attribute_to_the_innermost_limit() {
    let metrics = RateLimitMetrics::new();
    // Inner governor with a smaller burst rejects first; the outer
    // counter must skip the marked response (no double count).
    let inner = keyed_limit(10, 2, ClientIpExtractor::new(), test_denial)
        .expect("test constants are nonzero");
    let app = axum::Router::new()
        .route(
            "/api/media/check",
            axum::routing::post(|| async { "ok" }).get(|| async { "ok" }),
        )
        .layer(inner)
        .layer(axum::middleware::from_fn_with_state(
            RejectionCounter::new(metrics.clone(), PROXY_TOKEN),
            count_rejections,
        ))
        .layer(media_check_layer())
        .layer(axum::middleware::from_fn_with_state(
            RejectionCounter::new(metrics.clone(), PROXY_IP),
            count_rejections,
        ));
    for _ in 0..2 {
        let res = app.clone().oneshot(ip_request(local_ip(52))).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
    let res = app.oneshot(ip_request(local_ip(52))).await.unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(metrics.rejected(PROXY_TOKEN), 1);
    assert_eq!(metrics.rejected(PROXY_IP), 0);
}

#[test]
fn snapshot_shape_lists_all_limits() {
    let metrics = RateLimitMetrics::new();
    metrics.record_rejected(MEDIA_CHECK);
    metrics.record_rejected(MEDIA_CHECK);
    metrics.record_rejected("bogus-name");
    assert_eq!(
        serde_json::to_value(metrics.snapshot()).expect("snapshot serializes"),
        json!({
            "limits": {
                "proxy_ip": { "rejected": 0 },
                "proxy_token": { "rejected": 0 },
                "media_check": { "rejected": 2 },
                "playlist_preview": { "rejected": 0 },
            },
        })
    );
}
