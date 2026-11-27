use axum::Router;
use axum::http::StatusCode;
use tower::ServiceExt as _;

use bakawatch_api::routes::media::thumbnails::*;
use bakawatch_media::thumbnail::keys::thumbnail_key;
use bakawatch_media::thumbnail::{THUMBNAIL_CACHE_CONTROL, ThumbnailCache};

fn test_app(dir: &std::path::Path) -> Router {
    router_with_cache(ThumbnailCache::new(dir.to_path_buf()))
}

async fn get(app: Router, key: &str) -> axum::http::Response<axum::body::Body> {
    app.oneshot(
        axum::http::Request::builder()
            .uri(format!("/thumbnails/{key}"))
            .body(axum::body::Body::empty())
            .expect("thumbnail request builds"),
    )
    .await
    .expect("thumbnail route responds")
}

#[tokio::test]
async fn missing_and_malformed_keys_404() {
    let dir = std::env::temp_dir().join(format!("bakawatch-thumb-route-{}", std::process::id()));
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
        std::env::temp_dir().join(format!("bakawatch-thumb-route-hit-{}", std::process::id()));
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
