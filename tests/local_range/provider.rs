//! Provider interaction: the block cache avoiding a second read, and the
//! timeout answer when nobody replies.

use std::sync::atomic::Ordering;
use std::time::Duration;

use http::{Method, StatusCode};

use bakawatch_api::routes::local_range;

use super::common::*;

#[tokio::test]
async fn block_cache_hit_avoids_a_provider_read() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (provider_calls, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    for _ in 0..2 {
        let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
        let (status, _, body) = request(
            app,
            Method::GET,
            &get_uri(Some(&vt)),
            ip(7),
            Some("bytes=0-99"),
        )
        .await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(body.len(), 100);
    }
    assert_eq!(
        provider_calls.load(Ordering::SeqCst),
        1,
        "second GET must hit the block cache"
    );
    assert_eq!(state.pending.pending_count(), 0, "no request may leak");
}

#[tokio::test]
async fn provider_timeout_gives_504() {
    let (state, store) = test_state(Duration::from_millis(100)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    // No provider task: nobody answers the parked read.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert!(String::from_utf8_lossy(&body).contains("provider_timeout"));
    assert_eq!(
        state.pending.pending_count(),
        0,
        "timed-out request is dropped"
    );
}
