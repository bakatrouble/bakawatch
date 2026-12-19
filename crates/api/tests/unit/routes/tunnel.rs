use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::routing::post;
use bakawatch_api::routes::transport::tunnel::*;
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_telemetry::tunnel::TunnelTarget;
use tower::ServiceExt as _;

type Seen = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;

async fn handler(
    State((status, seen)): State<(StatusCode, Seen)>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> (StatusCode, [(&'static str, &'static str); 1]) {
    let text = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    seen.lock()
        .expect("lock")
        .push((text("x-sentry-auth"), text("content-type"), body.to_vec()));
    (status, [("x-sentry-rate-limits", "60:error")])
}

/// A stand-in Sentry server: records what it receives and answers `status`.
async fn upstream(status: StatusCode) -> (SocketAddr, Seen) {
    let seen: Seen = Arc::default();
    let app = Router::new()
        .route("/api/2/envelope/", post(handler))
        .with_state((status, seen.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, app).await });
    (addr, seen)
}

fn app(addr: SocketAddr) -> Router {
    let target = TunnelTarget::new(&format!("http://publickey@{addr}/2")).expect("dsn");
    Router::new().nest("/api", router(target, ClientIpExtractor::new()))
}

async fn post_envelope(app: Router, body: Vec<u8>) -> (StatusCode, Option<String>) {
    let mut request = Request::builder()
        .method("POST")
        .uri(TUNNEL_PATH)
        .header("content-type", "text/plain;charset=UTF-8")
        .body(Body::from(body))
        .expect("request");
    request.extensions_mut().insert(ConnectInfo(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        40000,
    )));
    let response = app.oneshot(request).await.expect("answers");
    let limits = response
        .headers()
        .get("x-sentry-rate-limits")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    (response.status(), limits)
}

#[tokio::test]
async fn forwards_an_envelope_for_the_project_and_relays_the_rate_limits() {
    let (addr, seen) = upstream(StatusCode::TOO_MANY_REQUESTS).await;
    let envelope =
        format!("{{\"dsn\":\"http://publickey@{addr}/2\"}}\n{{\"type\":\"event\"}}\n{{}}");
    let (status, limits) = post_envelope(app(addr), envelope.clone().into_bytes()).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(limits.as_deref(), Some("60:error"));
    let seen = seen.lock().expect("lock");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "Sentry sentry_version=7, sentry_key=publickey");
    assert_eq!(seen[0].1, "text/plain;charset=UTF-8");
    assert_eq!(seen[0].2, envelope.into_bytes());
}

#[tokio::test]
async fn refuses_an_envelope_for_another_project_without_forwarding() {
    let (addr, seen) = upstream(StatusCode::OK).await;
    let envelope = format!("{{\"dsn\":\"http://publickey@{addr}/9\"}}\n{{}}");
    let (status, _) = post_envelope(app(addr), envelope.into_bytes()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(seen.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn answers_bad_gateway_when_the_project_is_unreachable() {
    let closed = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        listener.local_addr().expect("addr")
    };
    let envelope = format!("{{\"dsn\":\"http://publickey@{closed}/2\"}}\n{{}}");
    let (status, _) = post_envelope(app(closed), envelope.into_bytes()).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}
