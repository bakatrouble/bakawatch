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
use bakawatch_ratelimit::keys::ClientIpExtractor;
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
pub fn build_router(
    traces_target: String,
    logs_target: String,
    traces_headers: HeaderMap,
    logs_headers: HeaderMap,
    client_ip: ClientIpExtractor,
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
        .layer(crate::ratelimit_layers::otlp_ip_limit(client_ip))
}

/// OTLP browser proxy, or `None` when telemetry is OFF (endpoint unset,
/// blank, or not a valid HTTP base URL — never panics on config input).
/// Headers come from the process environment (`OTEL_EXPORTER_OTLP_*HEADERS`).
#[must_use]
pub fn router(endpoint: Option<String>, client_ip: ClientIpExtractor) -> Option<Router> {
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
        client_ip,
    ))
}
