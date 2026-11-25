//! `GET /api/thumbnails/{key}`: serve cached playlist thumbnails.
//!
//! Keys are `sha256(source_url)` hex: they never contain the source URL,
//! and only keys already present in the cache are served (anything else
//! 404s, including malformed keys that could never name a cache file).
//! Served frames carry a long immutable cache header: a key addresses
//! exactly one source URL's frame.

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};

use crate::routes::http_problem::problem_for_status;
use bakawatch_media::thumbnail::{THUMBNAIL_CACHE_CONTROL, ThumbnailCache};

/// Production route over the shared disk cache.
pub fn router() -> Router {
    router_with_cache(ThumbnailCache::shared().clone())
}

/// Same route over an explicit cache (tests).
pub fn router_with_cache(cache: ThumbnailCache) -> Router {
    Router::new()
        .route("/thumbnails/{key}", get(serve_thumbnail))
        .with_state(cache)
}

/// Serve one cached JPEG, or a `404` problem when the key is malformed or
/// uncached.
async fn serve_thumbnail(State(cache): State<ThumbnailCache>, Path(key): Path<String>) -> Response {
    let Some(bytes) = cache.read_cached(&key).await else {
        return problem_for_status(StatusCode::NOT_FOUND);
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, "image/jpeg"),
            (axum::http::header::CACHE_CONTROL, THUMBNAIL_CACHE_CONTROL),
        ],
        bytes,
    )
        .into_response()
}
