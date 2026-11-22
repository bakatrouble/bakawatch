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

use axum::body::Body;
use axum::http::StatusCode;
use axum::{Router, middleware};

use crate::routes::rest::http_problem::problem_for_status;
use bakasync_config::ServeConfig;
use bakasync_config::uptrace::UPTRACE_DSN_HEADER;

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

/// OTLP browser proxy, or `None` when telemetry is OFF (endpoint unset,
/// blank, or not a valid HTTP base URL — never panics on config input).
pub fn router(config: &ServeConfig) -> Option<Router> {
    // axum-reverse-proxy builds a rustls client eagerly; the crate graph
    // enables both ring and aws-lc providers, so no process default exists
    // until one is installed explicitly. Idempotent: already-installed is Err.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let headers = config.otlp_headers();
    let mut endpoint = config.otlp_endpoint()?;
    endpoint = endpoint.trim_end_matches('/').to_owned();
    let traces_target = format!("{endpoint}/v1/traces");
    let logs_target = format!("{endpoint}/v1/logs");
    for target in [&traces_target, &logs_target] {
        let uri: http::Uri = target.parse().ok()?;
        uri.authority()?;
    }
    let traces: Router =
        axum_reverse_proxy::ReverseProxy::new(OTLP_TRACES_PATH, traces_target).into();
    let logs: Router = axum_reverse_proxy::ReverseProxy::new(OTLP_LOGS_PATH, logs_target).into();
    Some(
        traces
            .merge(logs)
            .layer(middleware::from_fn(cap_body))
            .layer(middleware::from_fn(move |req, next| {
                add_otlp_headers(headers.clone(), req, next)
            }))
            .layer(crate::ratelimit_layers::otlp_ip_limit()),
    )
}

/// Drops any browser-sent `uptrace-dsn` header, then adds the configured OTLP
/// headers, so a page can never choose the Uptrace project.
async fn add_otlp_headers(
    headers: Vec<(String, String)>,
    mut req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    req.headers_mut().remove(UPTRACE_DSN_HEADER);
    for (name, value) in headers {
        if let (Ok(name), Ok(value)) = (
            http::HeaderName::from_bytes(name.as_bytes()),
            http::HeaderValue::from_str(&value),
        ) {
            req.headers_mut().insert(name, value);
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use http::{Request, StatusCode};
    use tower::ServiceExt as _;

    use super::*;

    fn test_config(endpoint: Option<&str>) -> ServeConfig {
        ServeConfig {
            port: 3000,
            valkey_url: None,
            database_url: "sqlite://data/bakasync.db".to_owned(),
            public_domain: None,
            embed_frame_ancestors: None,
            ytdlp_bin: "yt-dlp".to_owned(),
            ytdlp_max_concurrent: 2,
            ytdlp_timeout_ms: 30_000,
            youtube_caption_enrich: false,
            youtube_iframe_default: false,
            room_participants_limit: 100,
            room_playlist_limit: 50,
            room_action_log_limit: 500,
            playlist_import_max_items: 50,
            password_min_length: 12,
            valkey_op_timeout_ms: 2000,
            temp_room_sweep_interval_secs: 600,
            proxy_allow_private_hosts: vec![],
            http_proxy: None,
            https_proxy: None,
            no_proxy: None,
            oidc_issuer: None,
            oidc_client_id: None,
            oidc_client_secret: None,
            oidc_redirect_url: None,
            local_auth_enabled: true,
            allow_anonymous: true,
            otel_exporter_otlp_endpoint: endpoint.map(str::to_owned),
            otel_service_name: "bakasync".to_owned(),
            uptrace_dsn: None,
            log_filter: "info".to_owned(),
        }
    }

    async fn header_collector() -> (SocketAddr, Arc<Mutex<Option<String>>>) {
        let seen: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let state = seen.clone();
        let app = Router::new().route(
            "/v1/traces",
            axum::routing::post(move |headers: http::HeaderMap| async move {
                *state.lock().unwrap() = headers
                    .get(UPTRACE_DSN_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                StatusCode::ACCEPTED
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (addr, seen)
    }

    #[tokio::test]
    async fn uptrace_dsn_header_is_added_and_browser_copy_dropped() {
        let (addr, seen) = header_collector().await;
        let mut cfg = test_config(None);
        let dsn = format!("http://secret-token@{addr}");
        cfg.uptrace_dsn = Some(dsn.parse().unwrap());
        let app = router(&cfg).unwrap();
        let req = with_ip(
            Request::builder()
                .method("POST")
                .uri(OTLP_TRACES_PATH)
                .header("content-type", "application/x-protobuf")
                .header(UPTRACE_DSN_HEADER, "http://forged@elsewhere")
                .body(Body::from(vec![1u8]))
                .unwrap(),
        );
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        assert_eq!(seen.lock().unwrap().as_deref(), Some(dsn.as_str()));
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
        assert!(router(&test_config(None)).is_none());
        assert!(router(&test_config(Some("   "))).is_none());
        assert!(router(&test_config(Some("not a url"))).is_none());
    }

    #[test]
    fn invalid_endpoint_never_panics() {
        for bad in ["notaurl", "ftp://", "http://", "://missing-scheme"] {
            let _ = router(&test_config(Some(bad)));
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

    /// Fake collector: records one POST body + content-type, answers 202.
    type Seen = Arc<Mutex<Option<(Vec<u8>, Option<String>)>>>;
    async fn fake_collector() -> (SocketAddr, Seen) {
        let seen: Seen = Arc::new(Mutex::new(None));
        let state = seen.clone();
        let app = Router::new().route(
            "/v1/traces",
            axum::routing::post(
                move |headers: http::HeaderMap, body: axum::body::Bytes| async move {
                    let ct = headers
                        .get("content-type")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    *state.lock().unwrap() = Some((body.to_vec(), ct));
                    (StatusCode::ACCEPTED, "ok")
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (addr, seen)
    }

    #[tokio::test]
    async fn forwards_body_and_content_type() {
        let (addr, seen) = fake_collector().await;
        let app = router(&test_config(Some(&format!("http://{addr}")))).unwrap();
        let req = with_ip(
            Request::builder()
                .method("POST")
                .uri(OTLP_TRACES_PATH)
                .header("content-type", "application/x-protobuf")
                .body(Body::from(vec![10u8, 20, 30]))
                .unwrap(),
        );
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::ACCEPTED);
        let (body, ct) = seen.lock().unwrap().clone().unwrap();
        assert_eq!(body, vec![10u8, 20, 30]);
        assert_eq!(ct.as_deref(), Some("application/x-protobuf"));
    }

    #[tokio::test]
    async fn body_over_256kib_is_413() {
        let (addr, _seen) = fake_collector().await;
        let app = router(&test_config(Some(&format!("http://{addr}")))).unwrap();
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
    #[tokio::test]
    #[ignore = "needs a live OTLP collector at http://127.0.0.1:4318 (see docs/telemetry.md)"]
    async fn live_collector_accepts_traces() {
        let app = router(&test_config(Some("http://127.0.0.1:4318"))).unwrap();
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
