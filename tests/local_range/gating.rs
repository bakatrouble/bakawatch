//! Viewer gating: the `vt` capability check, its IP bind, and the
//! owner-offline answer that keeps the capability alive.

use std::time::Duration;

use http::{Method, StatusCode};

use bakawatch_api::routes::local_range;

use super::common::*;

#[tokio::test]
async fn vt_validation_and_ip_bind() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    // Missing vt fails.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(None), ip(7), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Wrong vt fails.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(Some("wrong")), ip(7), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Correct vt binds to the first IP and serves.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), SIZE);

    // Another IP with the same vt fails.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(Some(&vt)), ip(9), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn owner_offline_is_410_and_the_capability_survives_the_return() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);

    // Provider leaves: the viewer gets the owner-offline answer, not 403, and
    // the capability is kept.
    assert!(state.providers.mark_unready(ROOM, MEDIA, 7));
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::GONE);
    assert!(String::from_utf8_lossy(&body).contains("owner_offline"));
    assert!(
        store
            .media
            .viewer_get(ROOM, VIEWER)
            .await
            .unwrap()
            .is_some()
    );

    // Owner back: the same vt serves again without a remint.
    state.providers.mark_ready(ROOM, MEDIA, OWNER, 7);
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), SIZE);
}
