//! `GET /api/fonts/{key}`: serve a cached subtitle font.
//!
//! Keys are `sha256(upstream URL)` hex and only keys already in the font cache
//! are served (anything else 404s, malformed keys included). Served fonts carry
//! a long immutable cache header, and responses are gzip-compressed when the
//! client accepts it.

use axum::{
    Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use tower_http::compression::CompressionLayer;

use crate::routes::transport::problem::problem_for_status;
use bakawatch_media::fonts::{FONT_CACHE_CONTROL, FontCache, font_mime};

/// Production route over the shared font cache.
pub fn router() -> Router {
    router_with_cache(FontCache::shared().clone())
}

/// Same route over an explicit cache (tests).
pub fn router_with_cache(cache: FontCache) -> Router {
    Router::new()
        .route("/fonts/{key}", get(serve_font))
        .layer(CompressionLayer::new().gzip(true))
        .with_state(cache)
}

/// Serve one cached font, or a `404` problem when the key is malformed or
/// uncached.
async fn serve_font(State(cache): State<FontCache>, Path(key): Path<String>) -> Response {
    let Some(bytes) = cache.read_cached(&key).await else {
        return problem_for_status(StatusCode::NOT_FOUND);
    };
    let mime = font_mime(&bytes);
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, FONT_CACHE_CONTROL),
        ],
        bytes,
    )
        .into_response()
}
