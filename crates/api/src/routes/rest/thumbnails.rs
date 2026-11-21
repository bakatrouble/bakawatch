//! `GET /api/thumbnails/{key}` (SYNC-147): serve cached playlist thumbnails.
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

use crate::routes::rest::http_problem::problem_for_status;
use bakasync_media::thumbnail::{THUMBNAIL_CACHE_CONTROL, ThumbnailCache};

/// Production route over the shared disk cache.
pub fn router() -> Router {
    router_with_cache(ThumbnailCache::shared().clone())
}

/// Same route over an explicit cache (tests).
pub fn router_with_cache(cache: ThumbnailCache) -> Router {
    Router::new()
        .route("/api/thumbnails/{key}", get(serve_thumbnail))
        .with_state(cache)
}

/// Serve one cached JPEG, or a `404` problem when the key is malformed or
/// uncached.
async fn serve_thumbnail(State(cache): State<ThumbnailCache>, Path(key): Path<String>) -> Response {
    let Some(path) = cache.cached_path(&key) else {
        return problem_for_status(StatusCode::NOT_FOUND);
    };
    let Ok(bytes) = tokio::fs::read(&path).await else {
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

#[cfg(test)]
mod tests {
    use tower::ServiceExt as _;

    use super::*;
    use bakasync_media::thumbnail::thumbnail_key;

    fn test_app(dir: &std::path::Path) -> Router {
        router_with_cache(ThumbnailCache::new(dir.to_path_buf()))
    }

    async fn get(app: Router, key: &str) -> axum::http::Response<axum::body::Body> {
        app.oneshot(
            axum::http::Request::builder()
                .uri(format!("/api/thumbnails/{key}"))
                .body(axum::body::Body::empty())
                .expect("thumbnail request builds"),
        )
        .await
        .expect("thumbnail route responds")
    }

    #[tokio::test]
    async fn missing_and_malformed_keys_404() {
        let dir = std::env::temp_dir().join(format!("bakasync-thumb-route-{}", std::process::id()));
        let app = test_app(&dir);
        let missing = thumbnail_key("https://cdn.example/never-generated.mp4");
        assert_eq!(
            get(app, &missing).await.status(),
            StatusCode::NOT_FOUND,
            "uncached keys 404"
        );
        let app = test_app(&dir);
        assert_eq!(
            get(app, "not-a-key").await.status(),
            StatusCode::NOT_FOUND,
            "malformed keys 404"
        );
        let app = test_app(&dir);
        assert_eq!(
            get(app, "../escape").await.status(),
            StatusCode::NOT_FOUND,
            "traversal keys 404"
        );
    }

    #[tokio::test]
    async fn cached_key_serves_jpeg_with_immutable_cache_header() {
        let dir =
            std::env::temp_dir().join(format!("bakasync-thumb-route-hit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let key = thumbnail_key("https://cdn.example/v.mp4");
        let cache = ThumbnailCache::new(dir.clone());
        let path = cache.path_for_key(&key).expect("valid key");
        // Minimal JPEG: SOI + EOI markers; the route serves bytes verbatim.
        std::fs::write(&path, [0xFF, 0xD8, 0xFF, 0xD9]).expect("seed cache file");
        let res = get(test_app(&dir), &key).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get(axum::http::header::CONTENT_TYPE)
                .expect("content type"),
            "image/jpeg"
        );
        assert_eq!(
            res.headers()
                .get(axum::http::header::CACHE_CONTROL)
                .expect("cache control"),
            THUMBNAIL_CACHE_CONTROL
        );
        let body = axum::body::to_bytes(res.into_body(), 1024)
            .await
            .expect("body reads");
        assert_eq!(body.as_ref(), [0xFF, 0xD8, 0xFF, 0xD9]);
        std::fs::remove_file(&path).ok();
    }
}
