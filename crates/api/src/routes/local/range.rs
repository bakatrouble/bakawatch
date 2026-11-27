//! `GET`/`HEAD /api/media/local/{id}`: capability-gated range
//! reads over cached 256 KiB blocks (`private, max-age=15`), with provider
//! fallback (504), 200/206/416, per-IP 2400/min + per-viewer 1200/min (10x) layers.

use std::net::IpAddr;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::get;

use crate::routes::local::gate::{LocalViewerExtractor, MaybePeer, client_address};
use crate::routes::transport::problem::problem_response;
use bakawatch_media::local::serve::{RangeKind, RangeRefusal, RangeService, ServedRange};
use bakawatch_media::local::{MAX_AGE_SECS, content_range_value};
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::http::LocalQuery;

pub const PROVIDER_TIMEOUT: Duration = Duration::from_secs(10);

/// Sustained per-viewer rate and burst (mirrors the proxy per-token 1200/min).
pub const LOCAL_VIEWER_PER_MINUTE: u32 = 1200;
pub const LOCAL_VIEWER_BURST: u32 = 1200;

/// [`LOCAL_VIEWER_PER_MINUTE`] as a [`NonZeroU32`], evaluated at compile
/// time so a zero literal fails the build. Shared by the range and HLS
/// routers.
pub(crate) const LOCAL_VIEWER_PER_MINUTE_NZ: std::num::NonZeroU32 =
    bakawatch_ratelimit::nonzero(LOCAL_VIEWER_PER_MINUTE);
/// [`LOCAL_VIEWER_BURST`] as a [`NonZeroU32`], evaluated at compile time
/// so a zero literal fails the build. Shared by the range and HLS routers.
pub(crate) const LOCAL_VIEWER_BURST_NZ: std::num::NonZeroU32 =
    bakawatch_ratelimit::nonzero(LOCAL_VIEWER_BURST);

/// Production range state from shared WS state. `None` without a store.
#[must_use]
pub fn live_range_service(hub: &RoomHub, client_ip: ClientIpExtractor) -> Option<RangeService> {
    Some(RangeService {
        store: hub.store().clone(),
        events: hub.fanout().sender(),
        pending: hub.pending_chunks().clone(),
        providers: hub.providers().clone(),
        provider_timeout: PROVIDER_TIMEOUT,
        client_ip,
    })
}

/// RFC 9457 problem for `GET`, bare status for `HEAD` (a `HEAD` answer has
/// no body, proxy parity). Built by direct assignment: `status` is already
/// a `StatusCode`, so this cannot fail.
fn error(status: StatusCode, message: &str, head_only: bool) -> Response {
    if head_only {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = status;
        return response;
    }
    problem_response(status, message, None)
}

/// Serve one range request (`client_ip` `None` fails closed with 500).
#[allow(
    clippy::too_many_arguments,
    reason = "handler receives each request part separately; a struct would only mirror the extractor list"
)]
#[allow(
    clippy::too_many_lines,
    reason = "range parse/authorize/fetch/respond pipeline shares the resolved meta."
)]
pub async fn serve_local_range(
    state: &RangeService,
    media_id: &str,
    vt: Option<&str>,
    uid: Option<&str>,
    client_ip: Option<IpAddr>,
    range: Option<&str>,
    head_only: bool,
) -> Response {
    match bakawatch_media::local::serve::serve(state, media_id, vt, uid, client_ip, range).await {
        Ok(served) => served_response(served, head_only),
        Err(refusal) => refusal_response(refusal, head_only),
    }
}

/// The HTTP response for a refused read.
pub(crate) fn refusal_response(refusal: RangeRefusal, head_only: bool) -> Response {
    match refusal {
        RangeRefusal::InvalidCapability => {
            error(StatusCode::FORBIDDEN, "invalid_capability", head_only)
        }
        RangeRefusal::ConnectInfoMissing => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "connect_info_missing",
            head_only,
        ),
        RangeRefusal::NotFound => error(StatusCode::NOT_FOUND, "not_found", head_only),
        RangeRefusal::StoreUnavailable => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_unavailable",
            head_only,
        ),
        RangeRefusal::NotReady => error(StatusCode::NOT_FOUND, "not_ready", head_only),
        RangeRefusal::OwnerOffline => error(StatusCode::GONE, "owner_offline", head_only),
        RangeRefusal::RangeNotSatisfiable { size } => {
            let mut response = error(
                StatusCode::RANGE_NOT_SATISFIABLE,
                "range_not_satisfiable",
                head_only,
            );
            if let Ok(value) = format!("bytes */{size}").parse() {
                response.headers_mut().insert(header::CONTENT_RANGE, value);
            }
            response
        }
        RangeRefusal::ProviderTimeout => {
            error(StatusCode::GATEWAY_TIMEOUT, "provider_timeout", head_only)
        }
        RangeRefusal::ProviderError => error(StatusCode::BAD_GATEWAY, "provider_error", head_only),
    }
}

/// The `200`/`206` response with the bytes (none for HEAD).
fn served_response(served: ServedRange, head_only: bool) -> Response {
    let status = match served.kind {
        RangeKind::Full => StatusCode::OK,
        RangeKind::Partial => StatusCode::PARTIAL_CONTENT,
    };
    let mut builder = Response::builder()
        .status(status)
        .header(
            "content-type",
            served
                .content_type
                .as_deref()
                .unwrap_or("application/octet-stream"),
        )
        .header("accept-ranges", "bytes")
        .header("cache-control", format!("private, max-age={MAX_AGE_SECS}"))
        .header("access-control-allow-origin", "*")
        .header("content-length", served.bytes.len().to_string());
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(
            "content-range",
            content_range_value(served.start, served.end, served.size),
        );
    }
    // The builder fails only on invalid status/header values; a corrupt
    // provider content-type answers 500 here instead of panicking.
    let body = if head_only {
        builder.body(Body::empty())
    } else {
        builder.body(Body::from(served.bytes))
    };
    match body {
        Ok(response) => response,
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_unavailable",
            head_only,
        ),
    }
}

/// Read a local file as capability-gated byte ranges.
/// Serves cached 256 KiB blocks (`private, max-age=15`). The `vt`/`uid`
/// query pair is required; the viewer id keys the per-viewer limit
/// (missing answers 400 like the governor's own denial).
/// @route GET /api/media/local/{id}
/// @tag Media
/// @scope http
/// @security none
/// @operation-id local_range_handler_get_api_media_local_id
/// @path-param id: String "Local media id"
/// @query-param vt: String "Viewer capability token"
/// @query-param uid: String "Viewer user id"
/// @return 200: { type: string, format: binary } application/octet-stream "Full body"
/// @return 206: { type: string, format: binary } application/octet-stream "Requested byte range"
/// @return 400: $ProblemBody application/problem+json "Missing viewer id"
/// @return 403: $ProblemBody application/problem+json "Missing or invalid viewer capability"
/// @return 404: $ProblemBody application/problem+json "Unknown id or media not ready"
/// @return 410: $ProblemBody application/problem+json "Provider offline (owner away; the capability stays valid)"
/// @return 416: $ProblemBody application/problem+json "Unsatisfiable range"
/// @return 429: $ProblemBody application/problem+json "Over a rate limit"
/// @return 500: $ProblemBody application/problem+json "Store failure or missing peer address"
/// @return 502: $ProblemBody application/problem+json "Provider answered with an error"
/// @return 504: $ProblemBody application/problem+json "Provider read timed out"
async fn local_range_handler(
    State(state): State<RangeService>,
    Path(media_id): Path<String>,
    Query(query): Query<LocalQuery>,
    method: Method,
    headers: HeaderMap,
    peer: MaybePeer,
) -> Response {
    let range = headers
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    serve_local_range(
        &state,
        &media_id,
        query.vt.as_deref(),
        query.uid.as_deref(),
        client_address(&state.client_ip, peer.0, &headers),
        range.as_deref(),
        method == Method::HEAD,
    )
    .await
}

/// Route for `GET`/`HEAD /api/media/local/{id}`: per-IP 2400/min + per-viewer 1200/min (10x).
pub fn router(state: RangeService) -> axum::Router {
    axum::Router::new()
        .route(
            "/media/local/{id}",
            get(local_range_handler).head(local_range_handler),
        )
        .layer(bakawatch_ratelimit::http::keyed_limit_nonzero(
            LOCAL_VIEWER_PER_MINUTE_NZ,
            LOCAL_VIEWER_BURST_NZ,
            LocalViewerExtractor,
            crate::ratelimit_layers::governor_problem,
        ))
        .layer(crate::ratelimit_layers::proxy_ip_limit(
            state.client_ip.clone(),
        ))
        .with_state(state)
}

/// Read a local file's headers as capability-gated byte ranges.
/// The `HEAD` form of [`local_range_handler`]: status and headers only. Every
/// answer is bodiless, including failures (the handler returns a bare status
/// for `HEAD`); a `416` still carries `Content-Range`.
/// @route HEAD /api/media/local/{id}
/// @tag Media
/// @scope http
/// @security none
/// @operation-id local_range_handler_head_api_media_local_id
/// @path-param id: String "Local media id"
/// @query-param vt: String "Viewer capability token"
/// @query-param uid: String "Viewer user id"
/// @return 200: "Full body headers (no body)"
/// @return 206: "Requested byte range headers (no body)"
/// @return 400: "Missing viewer id"
/// @return 403: "Missing or invalid viewer capability"
/// @return 404: "Unknown id or media not ready"
/// @return 410: "Provider offline (owner away; the capability stays valid)"
/// @return 416: "Unsatisfiable range; `Content-Range` carries the size"
/// @return 429: "Over a rate limit"
/// @return 500: "Store failure or missing peer address"
/// @return 502: "Provider answered with an error"
/// @return 504: "Provider read timed out"
#[allow(dead_code, reason = "anchors the OpenAPI HEAD operation; never called")]
fn local_range_head_annotations() {}
