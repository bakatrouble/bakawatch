use axum::Router;
use axum::http::StatusCode;
use tower::ServiceExt as _;

use bakawatch_api::routes::media::fonts::*;
use bakawatch_media::fonts::{FONT_CACHE_CONTROL, FontCache, font_key};

fn test_app(dir: &std::path::Path) -> Router {
    router_with_cache(FontCache::new(dir.to_path_buf()))
}

async fn get(app: Router, path: &str, gzip: bool) -> axum::http::Response<axum::body::Body> {
    let mut request = axum::http::Request::builder().uri(path);
    if gzip {
        request = request.header("accept-encoding", "gzip");
    }
    app.oneshot(
        request
            .body(axum::body::Body::empty())
            .expect("font request builds"),
    )
    .await
    .expect("font route responds")
}

#[tokio::test]
async fn uncached_and_malformed_keys_404() {
    let dir = std::env::temp_dir().join(format!("bakawatch-font-route-{}", std::process::id()));
    let missing = font_key("https://jf.example/FallbackFont/Fonts/never.ttf?ApiKey=k");
    assert_eq!(
        get(test_app(&dir), &format!("/fonts/{missing}"), false)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(test_app(&dir), "/fonts/not-a-key", false)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn cached_font_is_served_gzipped_with_an_immutable_header() {
    let dir = std::env::temp_dir().join(format!("bakawatch-font-hit-{}", std::process::id()));
    let cache = FontCache::new(dir.clone());
    let bytes = vec![0_u8; 4096];
    let upstream = "https://jf.example/FallbackFont/Fonts/Arial-Regular-0a1b2c3d.ttf?ApiKey=k";
    let key = cache.store(upstream, &bytes).await.expect("stored");
    let response = get(test_app(&dir), &format!("/fonts/{key}"), true).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], FONT_CACHE_CONTROL);
    assert_eq!(response.headers()["content-type"], "font/ttf");
    assert_eq!(response.headers()["content-encoding"], "gzip");
}
