//! Browser telemetry tunnel: `POST /api/otlp/v1/traces`.
//!
//! Content blockers drop requests to Sentry servers, so the page posts its
//! envelopes (events, transactions, logs, replays) here and the server
//! forwards them to the browser project. The path keeps the name the old
//! same-origin OTLP proxy had. Only envelopes addressed to the configured
//! browser DSN are forwarded; everything else is a `400`. Mounted only when a
//! browser DSN is set; otherwise the path answers `404`.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::post;
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_telemetry::tunnel::TunnelTarget;

use crate::ratelimit_layers::telemetry_tunnel_limit;

/// The tunnel's path, as the page's Sentry client is told.
pub const TUNNEL_PATH: &str = "/api/otlp/v1/traces";
/// Largest envelope accepted; a replay segment is the biggest item.
pub const TUNNEL_BODY_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Headers the server's answer passes back: the SDK reads them to back off.
const RELAYED: [HeaderName; 2] = [
    header::RETRY_AFTER,
    HeaderName::from_static("x-sentry-rate-limits"),
];

#[derive(Clone)]
struct TunnelState {
    target: Arc<TunnelTarget>,
    client: reqwest::Client,
}

async fn tunnel(State(state): State<TunnelState>, headers: HeaderMap, body: Bytes) -> Response {
    if !state.target.accepts(&body) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut request = state
        .client
        .post(state.target.url())
        .header("x-sentry-auth", state.target.auth())
        .body(body);
    for name in [header::CONTENT_TYPE, header::CONTENT_ENCODING] {
        if let Some(value) = headers.get(&name) {
            request = request.header(name, value);
        }
    }
    let Ok(answer) = request.send().await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = answer.status();
    for name in RELAYED {
        if let Some(value) = answer.headers().get(&name) {
            response.headers_mut().insert(name, value.clone());
        }
    }
    response
}

/// Router serving the tunnel, under the `/api` nest. Merge with the other
/// routers.
pub fn router(target: TunnelTarget, client_ip: ClientIpExtractor) -> Router {
    Router::new()
        .route("/otlp/v1/traces", post(tunnel))
        .layer(DefaultBodyLimit::max(TUNNEL_BODY_LIMIT_BYTES))
        .layer(telemetry_tunnel_limit(client_ip))
        .with_state(TunnelState {
            target: Arc::new(target),
            client: reqwest::Client::new(),
        })
}
