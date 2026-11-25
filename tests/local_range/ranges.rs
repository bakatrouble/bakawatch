//! Range and method semantics: full, valid, open-ended, suffix, invalid and
//! out-of-range headers, plus HEAD.

use std::time::Duration;

use http::{Method, StatusCode};

use bakawatch_api::routes::local_range;

use super::common::*;

#[tokio::test]
async fn range_rules_cover_full_valid_invalid_and_out_of_range() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data.clone());
    ready.await.unwrap();
    let size = SIZE as u64;

    // No range: 200 with the whole object and private max-age=15.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, data);
    assert!(headers.get("content-range").is_none());
    assert_eq!(headers["cache-control"], "private, max-age=15");
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(headers["content-type"], "video/mp4");

    // Valid range: 206 with content-range.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=0-99"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers["content-range"], format!("bytes 0-99/{size}"));
    assert_eq!(body, data[..100]);

    // Open-ended and suffix ranges.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=599990-"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, data[599_990..]);

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=-50"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        headers["content-range"],
        format!("bytes 599950-599999/{size}")
    );
    assert_eq!(body, data[SIZE - 50..]);

    // Invalid range header is ignored: 200 full.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=abc"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, data);

    // Out of range: 416 with the */size form.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, _) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=600000-"),
    )
    .await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(headers["content-range"], format!("bytes */{size}"));
}

#[tokio::test]
async fn head_returns_headers_without_body() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(
        app,
        Method::HEAD,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=0-99"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers["content-length"], "100");
    assert_eq!(
        headers["content-range"],
        format!("bytes 0-99/{}", SIZE as u64)
    );
    assert_eq!(body, [] as [u8; 0]);

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) =
        request(app, Method::HEAD, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-length"], SIZE.to_string());
    assert_eq!(body, [] as [u8; 0]);
}
