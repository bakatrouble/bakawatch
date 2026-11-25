//! Same-origin OTLP proxy.
//!
//! Browsers cannot reach the collector directly, so the backend forwards
//! `POST /api/otlp/v1/traces` and `POST /api/otlp/v1/logs` to
//! `{OTEL_EXPORTER_OTLP_ENDPOINT}/v1/traces|/v1/logs` with
//! `axum-reverse-proxy` (same crate and `ReverseProxy::new` style as the web
//! bundle's dev proxy). Only these two exact paths are forwarded — there is
//! no path parameter and nothing else is proxied, so no traversal is
//! possible. Bodies are capped at 256 KiB (413 above) and the per-IP
//! rate limit (`otlp_ip_limit`, 120/min) applies.
//!
//! The router exists only when the endpoint is set; otherwise these paths
//! stay unmounted and answer 404.

//! The collector may require auth (a gate in front of it). The backend's
//! exporter gets its headers from `OTEL_EXPORTER_OTLP_*HEADERS`; the proxy
//! attaches the same headers per signal (see
//! [`bakawatch_telemetry::otlp_headers`]) so browser traffic authenticates the
//! same way. Each signal's headers go on its own router, so they never leak
//! across signals.

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::{Router, middleware};
use bakawatch_telemetry::otlp_headers::{Signal, otlp_headers};

use crate::routes::http_problem::problem_for_status;

/// Same-origin browser proxy paths.
pub const OTLP_TRACES_PATH: &str = "/api/otlp/v1/traces";
/// Same-origin browser proxy paths.
pub const OTLP_LOGS_PATH: &str = "/api/otlp/v1/logs";
/// Browser OTLP POST bodies above this are rejected with 413.
pub const OTLP_BODY_LIMIT_BYTES: usize = 256 * 1024;

/// Reject bodies over `limit` with 413 before proxying. The body is
/// reconstituted for the upstream request, so at most `limit` bytes are
/// ever buffered per request.
async fn cap_body(req: axum::extract::Request, next: middleware::Next) -> axum::response::Response {
    let (parts, body) = req.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, OTLP_BODY_LIMIT_BYTES).await else {
        return problem_for_status(StatusCode::PAYLOAD_TOO_LARGE);
    };
    next.run(axum::extract::Request::from_parts(parts, Body::from(bytes)))
        .await
}

/// Insert `headers` into the outgoing request, replacing any existing value
/// for the same header name. A browser never sets these; insert-over-append
/// keeps the forwarded request deterministic.
fn apply_headers(target: &mut HeaderMap, headers: &HeaderMap) {
    for name in headers.keys() {
        target.remove(name);
    }
    for (name, value) in headers {
        target.append(name.clone(), value.clone());
    }
}

/// Middleware for one signal's router: attaches that signal's headers.
async fn attach_headers(
    State(headers): State<HeaderMap>,
    mut req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    apply_headers(req.headers_mut(), &headers);
    next.run(req).await
}

/// Proxy routers for both signals, each with its own resolved headers.
fn build_router(
    traces_target: String,
    logs_target: String,
    traces_headers: HeaderMap,
    logs_headers: HeaderMap,
) -> Router {
    // axum-reverse-proxy builds a rustls client eagerly; the crate graph
    // enables both ring and aws-lc providers, so no process default exists
    // until one is installed explicitly. Idempotent: already-installed is Err.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let traces: Router =
        axum_reverse_proxy::ReverseProxy::new(OTLP_TRACES_PATH, traces_target).into();
    let traces = traces.layer(middleware::from_fn_with_state(
        traces_headers,
        attach_headers,
    ));
    let logs: Router = axum_reverse_proxy::ReverseProxy::new(OTLP_LOGS_PATH, logs_target).into();
    let logs = logs.layer(middleware::from_fn_with_state(logs_headers, attach_headers));
    traces
        .merge(logs)
        .layer(middleware::from_fn(cap_body))
        .layer(crate::ratelimit_layers::otlp_ip_limit())
}

/// OTLP browser proxy, or `None` when telemetry is OFF (endpoint unset,
/// blank, or not a valid HTTP base URL — never panics on config input).
/// Headers come from the process environment (`OTEL_EXPORTER_OTLP_*HEADERS`).
#[must_use]
pub fn router(endpoint: Option<String>) -> Option<Router> {
    let mut endpoint = endpoint?;
    endpoint = endpoint.trim_end_matches('/').to_owned();
    let traces_target = format!("{endpoint}/v1/traces");
    let logs_target = format!("{endpoint}/v1/logs");
    for target in [&traces_target, &logs_target] {
        let uri: http::Uri = target.parse().ok()?;
        uri.authority()?;
    }
    Some(build_router(
        traces_target,
        logs_target,
        otlp_headers(Signal::Traces),
        otlp_headers(Signal::Logs),
    ))
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use bakawatch_telemetry::otlp_headers::{GENERIC_HEADERS_VAR, otlp_headers_with};
    use http::{Request, StatusCode};
    use tower::ServiceExt as _;

    use super::*;

    fn endpoint(raw: Option<&str>) -> Option<String> {
        raw.map(str::to_owned)
    }

    fn with_ip(mut req: Request<Body>) -> Request<Body> {
        req.extensions_mut().insert(ConnectInfo(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            40000,
        )));
        req
    }

    #[test]
    fn no_router_without_endpoint() {
        assert!(router(endpoint(None)).is_none());
        assert!(router(endpoint(Some("   "))).is_none());
        assert!(router(endpoint(Some("not a url"))).is_none());
    }

    #[test]
    fn invalid_endpoint_never_panics() {
        for bad in ["notaurl", "ftp://", "http://", "://missing-scheme"] {
            let _ = router(endpoint(Some(bad)));
        }
    }

    #[tokio::test]
    async fn unmounted_paths_are_404() {
        // Without the proxy router, OTLP paths answer 404.
        let app = Router::<()>::new();
        let req = with_ip(
            Request::builder()
                .method("POST")
                .uri(OTLP_TRACES_PATH)
                .body(Body::from("hi"))
                .unwrap(),
        );
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    /// One POST the fake collector received.
    #[derive(Debug, Clone)]
    struct Forwarded {
        path: &'static str,
        body: Vec<u8>,
        content_type: Option<String>,
        authorization: Option<String>,
    }

    /// Everything the fake collector received, in arrival order.
    type Seen = Arc<Mutex<Vec<Forwarded>>>;

    /// Handler for one collector path: records the POST, answers 202.
    fn record_as(
        path: &'static str,
        seen: Seen,
    ) -> impl Fn(HeaderMap, axum::body::Bytes) -> std::future::Ready<StatusCode> + Clone + Send + Sync
    {
        move |headers: HeaderMap, body: axum::body::Bytes| {
            let header = |name: &str| {
                headers
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            seen.lock().unwrap().push(Forwarded {
                path,
                body: body.to_vec(),
                content_type: header("content-type"),
                authorization: header("authorization"),
            });
            std::future::ready(StatusCode::ACCEPTED)
        }
    }

    /// Fake collector for both signal paths.
    async fn fake_collector() -> (SocketAddr, Seen) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route(
                "/v1/traces",
                axum::routing::post(record_as("/v1/traces", seen.clone())),
            )
            .route(
                "/v1/logs",
                axum::routing::post(record_as("/v1/logs", seen.clone())),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (addr, seen)
    }

    /// Proxy router pointed at `addr`, with explicit per-signal headers
    /// (the same resolution `router()` does from the environment).
    fn proxy_with(addr: SocketAddr, traces: HeaderMap, logs: HeaderMap) -> Router {
        build_router(
            format!("http://{addr}/v1/traces"),
            format!("http://{addr}/v1/logs"),
            traces,
            logs,
        )
    }

    fn post(path: &str, body: Vec<u8>) -> Request<Body> {
        with_ip(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/x-protobuf")
                .body(Body::from(body))
                .unwrap(),
        )
    }

    #[tokio::test]
    async fn forwards_body_and_content_type() {
        let (addr, seen) = fake_collector().await;
        let app = router(endpoint(Some(&format!("http://{addr}")))).unwrap();
        let req = post(OTLP_TRACES_PATH, vec![10u8, 20, 30]);
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let got = seen.lock().unwrap().last().cloned().unwrap();
        assert_eq!(got.path, "/v1/traces");
        assert_eq!(got.body, vec![10u8, 20, 30]);
        assert_eq!(got.content_type.as_deref(), Some("application/x-protobuf"));
    }

    #[tokio::test]
    async fn forwards_signal_specific_auth_header() {
        // Traces gets its own Authorization; logs gets the generic one.
        // Each must arrive on its own signal only.
        let (addr, seen) = fake_collector().await;
        let lookup = |name: &str| match name {
            "OTEL_EXPORTER_OTLP_TRACES_HEADERS" => {
                Some("Authorization=Basic%20dHJhY2U=".to_owned())
            }
            "OTEL_EXPORTER_OTLP_HEADERS" => Some("Authorization=Bearer%20logs-token".to_owned()),
            _ => None,
        };
        let app = proxy_with(
            addr,
            otlp_headers_with(Signal::Traces, lookup),
            otlp_headers_with(Signal::Logs, lookup),
        );

        let res = app
            .clone()
            .oneshot(post(OTLP_TRACES_PATH, vec![1u8]))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let res = app.oneshot(post(OTLP_LOGS_PATH, vec![2u8])).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);

        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].path, "/v1/traces");
        assert_eq!(seen[0].authorization.as_deref(), Some("Basic dHJhY2U="));
        assert_eq!(seen[1].path, "/v1/logs");
        assert_eq!(seen[1].authorization.as_deref(), Some("Bearer logs-token"));
    }

    #[tokio::test]
    async fn no_auth_header_forwarded_when_unset() {
        let (addr, seen) = fake_collector().await;
        let none = HeaderMap::new();
        let app = proxy_with(addr, none.clone(), none);
        let res = app
            .oneshot(post(OTLP_TRACES_PATH, vec![1u8]))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let got = seen.lock().unwrap().last().cloned().unwrap();
        assert_eq!(got.authorization, None);
    }

    #[tokio::test]
    async fn configured_header_replaces_client_supplied_value() {
        let (addr, seen) = fake_collector().await;
        let headers = otlp_headers_with(Signal::Traces, |name| {
            (name == GENERIC_HEADERS_VAR).then(|| "Authorization=from-config".to_owned())
        });
        let app = proxy_with(addr, headers.clone(), headers);
        let req = with_ip(
            Request::builder()
                .method("POST")
                .uri(OTLP_TRACES_PATH)
                .header("authorization", "from-client")
                .body(Body::from(vec![1u8]))
                .unwrap(),
        );
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let got = seen.lock().unwrap().last().cloned().unwrap();
        assert_eq!(got.authorization.as_deref(), Some("from-config"));
    }

    #[tokio::test]
    async fn body_over_256kib_is_413() {
        let (addr, _seen) = fake_collector().await;
        let app = router(endpoint(Some(&format!("http://{addr}")))).unwrap();
        let big = vec![0u8; OTLP_BODY_LIMIT_BYTES + 1];
        let req = with_ip(
            Request::builder()
                .method("POST")
                .uri(OTLP_LOGS_PATH)
                .header("content-type", "application/x-protobuf")
                .body(Body::from(big))
                .unwrap(),
        );
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// Live collector check (needs Alloy/OTel on :4318). Documents the
    /// end-to-end wiring; ignored in normal runs.
    #[ignore = "needs a live OTLP collector at http://127.0.0.1:4318 (see docs/telemetry.md)"]
    #[tokio::test]
    async fn live_collector_accepts_traces() {
        let app = router(endpoint(Some("http://127.0.0.1:4318"))).unwrap();
        let req = with_ip(
            Request::builder()
                .method("POST")
                .uri(OTLP_TRACES_PATH)
                .header("content-type", "application/x-protobuf")
                .body(Body::from(vec![1u8]))
                .unwrap(),
        );
        let res = app.oneshot(req).await.unwrap();
        assert!(
            res.status().is_success() || res.status().is_client_error(),
            "collector answered {}",
            res.status()
        );
    }
}
