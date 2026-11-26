//! `GET /api/media/local/{id}/hls[/{variantId}]` (L03).
//!
//! Master playlist (multi-variant when ABR is ready, single-variant fallback
//! wrapping the parent file otherwise) and single-segment VOD variant
//! playlists whose segments are byte ranges over the range route. Both are
//! written with `m3u8-rs`, gated exactly like L01's range route (meta ready,
//! `vt`/`uid` viewer capability, provider online → 410), and served as
//! `application/vnd.apple.mpegurl` with `private, max-age=5`.

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;

use crate::routes::http_problem::problem_response;
use crate::routes::local_gate::{LocalViewerExtractor, MaybePeer, client_address};
use crate::routes::local_range;
use bakawatch_media::local::hls::{HLS_CONTENT_TYPE, HLS_MAX_AGE_SECS};
use bakawatch_media::local::serve::{HlsRefusal, RangeService, master_playlist, variant_playlist};
use bakawatch_schema::http::HlsQuery;

/// RFC 9457 problem body; the message is the stable error code (HLS routes
/// are GET-only, so no HEAD form needed).
fn error(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

/// The L01 viewer gate: parent meta ready with a known size, `vt`/`uid`
/// valid for the request IP, provider online (while the owner is away the
/// viewer capability stays valid and the answer is 410). Errors are `(status, code)` pairs; the
/// handlers render them (a `Result<_, Response>` would trip
/// `result_large_err`: `Response` is ≥128 bytes).
fn playlist_response(text: String) -> Response {
    let len = text.len();
    let mut response = Response::new(Body::from(text));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(HLS_CONTENT_TYPE),
    );
    if let Ok(cache) = format!("private, max-age={HLS_MAX_AGE_SECS}").parse() {
        headers.insert(header::CACHE_CONTROL, cache);
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    // `len` is digits, so this always parses; the `if let` keeps the
    // impossible failure from panicking.
    if let Ok(length) = len.to_string().parse() {
        headers.insert(header::CONTENT_LENGTH, length);
    }
    response
}

/// Fetch the HLS master playlist.
/// One variant per ABR rendition, else a single variant wrapping the
/// parent file.
/// @route GET /api/media/local/{id}/hls
/// @tag Media
/// @scope http
/// @security none
/// @path-param id: String "Local media id"
/// @query-param vt: String "Viewer capability token"
/// @query-param uid: String "Viewer user id"
/// @return 200: { type: string } application/vnd.apple.mpegurl "Master playlist"
/// @return 403: $ProblemBody application/problem+json "Missing or invalid viewer capability"
/// @return 404: $ProblemBody application/problem+json "Unknown id or media not ready"
/// @return 410: $ProblemBody application/problem+json "Provider offline (owner away; the capability stays valid)"
/// @return 429: $ProblemBody application/problem+json "Over a rate limit"
/// @return 500: $ProblemBody application/problem+json "Store failure or missing peer address"
async fn master_handler(
    State(state): State<RangeService>,
    Path(media_id): Path<String>,
    Query(query): Query<HlsQuery>,
    headers: HeaderMap,
    peer: MaybePeer,
) -> Response {
    match master_playlist(
        &state,
        &media_id,
        query.vt.as_deref(),
        query.uid.as_deref(),
        client_address(&state.client_ip, peer.0, &headers),
    )
    .await
    {
        Ok(text) => playlist_response(text),
        Err(refusal) => local_range::refusal_response(refusal, false),
    }
}

/// Fetch an HLS variant playlist.
/// VOD, fixed 6 s segments as byte ranges of the file.
/// @route GET /api/media/local/{id}/hls/{variantId}
/// @tag Media
/// @scope http
/// @security none
/// @path-param id: String "Local media id"
/// @path-param variantId: String "ABR rendition file, or the parent id itself"
/// @query-param vt: String "Viewer capability token"
/// @query-param uid: String "Viewer user id"
/// @return 200: { type: string } application/vnd.apple.mpegurl "Variant playlist"
/// @return 403: $ProblemBody application/problem+json "Missing or invalid viewer capability"
/// @return 404: $ProblemBody application/problem+json "Unknown id, media not ready, or unknown variant"
/// @return 410: $ProblemBody application/problem+json "Provider offline (owner away; the capability stays valid)"
/// @return 429: $ProblemBody application/problem+json "Over a rate limit"
/// @return 500: $ProblemBody application/problem+json "Store failure or missing peer address"
async fn variant_handler(
    State(state): State<RangeService>,
    Path((media_id, variant_id)): Path<(String, String)>,
    Query(query): Query<HlsQuery>,
    headers: HeaderMap,
    peer: MaybePeer,
) -> Response {
    match variant_playlist(
        &state,
        &media_id,
        &variant_id,
        query.vt.as_deref(),
        query.uid.as_deref(),
        client_address(&state.client_ip, peer.0, &headers),
    )
    .await
    {
        Ok(text) => playlist_response(text),
        Err(HlsRefusal::Gate(refusal)) => local_range::refusal_response(refusal, false),
        Err(HlsRefusal::VariantNotFound) => error(StatusCode::NOT_FOUND, "variant_not_found"),
        Err(HlsRefusal::NotReady) => error(StatusCode::NOT_FOUND, "not_ready"),
    }
}

/// Routes for the master and variant playlists with the rate-limit layers:
/// per-IP 2400/min (reused) + per-viewer 1200/min (reused).
pub fn router(state: RangeService) -> axum::Router {
    axum::Router::new()
        .route("/media/local/{id}/hls", get(master_handler))
        .route("/media/local/{id}/hls/{variantId}", get(variant_handler))
        .layer(bakawatch_ratelimit::http::keyed_limit_nonzero(
            crate::routes::local_range::LOCAL_VIEWER_PER_MINUTE_NZ,
            crate::routes::local_range::LOCAL_VIEWER_BURST_NZ,
            LocalViewerExtractor,
            crate::ratelimit_layers::governor_problem,
        ))
        .layer(crate::ratelimit_layers::proxy_ip_limit(
            state.client_ip.clone(),
        ))
        .with_state(state)
}
