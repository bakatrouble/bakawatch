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
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;

use crate::routes::rest::http_problem::problem_response;
use crate::routes::rest::local_gate::{LocalViewerExtractor, MaybePeer};
use crate::routes::rest::local_range::LocalRangeState;
use crate::routes::rest::schema::local_hls::HlsQuery;
use bakasync_media::local::{
    HLS_CONTENT_TYPE, HLS_MAX_AGE_SECS, LocalMediaMeta, LocalStore, ValidateOutcome,
    invalidate_room_viewers, master_playlist_text, validate_viewer_capability,
    variant_playlist_text,
};

/// RFC 9457 problem body; the message is the stable error code (HLS routes
/// are GET-only, so no HEAD form needed).
fn error(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

/// The L01 viewer gate: parent meta ready with a known size, `vt`/`uid`
/// valid for the request IP, provider online (zero presence invalidates the
/// room's viewers and answers 410). Errors are `(status, code)` pairs; the
/// handlers render them (a `Result<_, Response>` would trip
/// `result_large_err`: `Response` is ≥128 bytes).
async fn gate<S: LocalStore>(
    state: &LocalRangeState<S>,
    media_id: &str,
    vt: Option<&str>,
    uid: Option<&str>,
    peer: Option<std::net::IpAddr>,
) -> Result<LocalMediaMeta, (StatusCode, &'static str)> {
    let (Some(vt), Some(uid)) = (vt, uid) else {
        return Err((StatusCode::FORBIDDEN, "invalid_capability"));
    };
    let Some(ip) = peer else {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "connect_info_missing"));
    };
    let meta = match state.store.meta_get(media_id).await {
        Ok(Some(meta)) => meta,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "not_found")),
        Err(_) => {
            return Err((StatusCode::INTERNAL_SERVER_ERROR, "store_unavailable"));
        }
    };
    if !meta.ready || meta.size_bytes.unwrap_or(0) == 0 {
        return Err((StatusCode::NOT_FOUND, "not_ready"));
    }
    match validate_viewer_capability(&state.store, &meta.room_id, uid, vt, &ip.to_string()).await {
        Ok(ValidateOutcome::Valid) => {}
        Ok(ValidateOutcome::Invalid) => {
            return Err((StatusCode::FORBIDDEN, "invalid_capability"));
        }
        Err(_) => {
            return Err((StatusCode::INTERNAL_SERVER_ERROR, "store_unavailable"));
        }
    }
    if !state.providers.is_online(&meta.room_id, &meta.id) {
        if let Err(err) = invalidate_room_viewers(&state.store, &meta.room_id).await {
            tracing::warn!(room = %bakasync_domain::redact::redact("room", &meta.room_id), %err, "local hls: viewer invalidation failed");
        }
        return Err((StatusCode::GONE, "owner_offline"));
    }
    Ok(meta)
}

/// Playlist body: HLS content type, short private cache, open CORS.
/// Built by direct field assignment (no builder `Result`): the status and
/// content type are fixed, and the numeric cache/length values always parse,
/// so a corrupt-looking value skips its header instead of panicking.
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
/// @return 410: $ProblemBody application/problem+json "Provider offline; room viewers invalidated"
/// @return 429: $ProblemBody application/problem+json "Over a rate limit"
/// @return 500: $ProblemBody application/problem+json "Store failure or missing peer address"
async fn master_handler<S>(
    State(state): State<LocalRangeState<S>>,
    Path(media_id): Path<String>,
    Query(query): Query<HlsQuery>,
    MaybePeer(peer): MaybePeer,
) -> Response
where
    S: LocalStore + Clone + Send + Sync + 'static,
{
    let meta = match gate(
        &state,
        &media_id,
        query.vt.as_deref(),
        query.uid.as_deref(),
        peer,
    )
    .await
    {
        Ok(meta) => meta,
        Err((status, message)) => return error(status, message),
    };
    let (Some(vt), Some(uid)) = (query.vt, query.uid) else {
        return error(StatusCode::FORBIDDEN, "invalid_capability");
    };
    let text = master_playlist_text(
        &meta.id,
        meta.content_type.as_deref(),
        meta.abr.as_ref(),
        &vt,
        &uid,
    );
    playlist_response(text)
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
/// @return 410: $ProblemBody application/problem+json "Provider offline; room viewers invalidated"
/// @return 429: $ProblemBody application/problem+json "Over a rate limit"
/// @return 500: $ProblemBody application/problem+json "Store failure or missing peer address"
async fn variant_handler<S>(
    State(state): State<LocalRangeState<S>>,
    Path((media_id, variant_id)): Path<(String, String)>,
    Query(query): Query<HlsQuery>,
    MaybePeer(peer): MaybePeer,
) -> Response
where
    S: LocalStore + Clone + Send + Sync + 'static,
{
    // Same gate as the range route.
    let meta = match gate(
        &state,
        &media_id,
        query.vt.as_deref(),
        query.uid.as_deref(),
        peer,
    )
    .await
    {
        Ok(meta) => meta,
        Err((status, message)) => return error(status, message),
    };
    let (Some(vt), Some(uid)) = (query.vt, query.uid) else {
        return error(StatusCode::FORBIDDEN, "invalid_capability");
    };
    let (file_id, size, duration) = match meta.abr.as_ref() {
        Some(abr) => match abr.variants.iter().find(|v| v.local_media_id == variant_id) {
            Some(variant) => match variant.size_bytes {
                Some(size) if size > 0 => (variant.local_media_id.clone(), size, abr.duration_sec),
                _ => return error(StatusCode::NOT_FOUND, "not_ready"),
            },
            None => return error(StatusCode::NOT_FOUND, "variant_not_found"),
        },
        None if variant_id == meta.id => (
            meta.id.clone(),
            meta.size_bytes.unwrap_or(0),
            bakasync_media::local::SEGMENT_SECS,
        ),
        None => return error(StatusCode::NOT_FOUND, "variant_not_found"),
    };
    if size == 0 {
        return error(StatusCode::NOT_FOUND, "not_ready");
    }
    playlist_response(variant_playlist_text(&file_id, size, duration, &vt, &uid))
}

/// Routes for the master and variant playlists with the rate-limit layers:
/// per-IP 240/min (reused) + per-viewer 120/min (reused).
pub fn router<S>(state: LocalRangeState<S>) -> axum::Router
where
    S: LocalStore + Clone + Send + Sync + 'static,
{
    axum::Router::new()
        .route("/media/local/{id}/hls", get(master_handler::<S>))
        .route(
            "/media/local/{id}/hls/{variantId}",
            get(variant_handler::<S>),
        )
        .layer(bakasync_ratelimit::http::keyed_limit_nonzero(
            crate::routes::rest::local_range::LOCAL_VIEWER_PER_MINUTE_NZ,
            crate::routes::rest::local_range::LOCAL_VIEWER_BURST_NZ,
            LocalViewerExtractor,
            crate::ratelimit_layers::governor_problem,
        ))
        .layer(crate::ratelimit_layers::proxy_ip_limit())
        .with_state(state)
}
