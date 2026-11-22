//! Gating: unknown tokens, deleted or failing rooms, SSRF rechecks,
//! redirects, and stale upstreams.

use axum::http::StatusCode;

use bakasync_media::proxy::{MintMeta, UpstreamResponse};

use super::fakes::*;

#[tokio::test]
async fn missing_token_is_404_with_json_for_get_and_empty_for_head() {
    let f = fixture().await;
    let (status, _, body) = fetch(f.state.clone(), "nope", false, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_problem(&body, "Proxy%20token%20expired", "Proxy token expired");
    let (status, _, body) = fetch(f.state, "nope", true, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, [] as [u8; 0]);
}

#[tokio::test]
async fn deleted_room_rejects_its_tokens_with_404() {
    let f = fixture().await;
    let token = mint(
        &f.state,
        MintMeta {
            room_id: Some("gone".to_owned()),
            ..Default::default()
        },
    )
    .await;
    let mut denied = f.state.clone();
    denied.rooms = FakeRooms {
        exists: false,
        fail: false,
    };
    let (status, _, _) = fetch(denied, &token, false, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        f.transport.seen().is_empty(),
        "no upstream fetch after room rejection"
    );
}

#[tokio::test]
async fn room_check_failure_is_fail_closed_500() {
    let f = fixture().await;
    let token = mint(
        &f.state,
        MintMeta {
            room_id: Some("r".to_owned()),
            ..Default::default()
        },
    )
    .await;
    let mut broken = f.state.clone();
    broken.rooms = FakeRooms {
        exists: true,
        fail: true,
    };
    let (status, _, _) = fetch(broken, &token, false, None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn ssrf_recheck_blocks_a_private_redirect_target() {
    let f = fixture().await;
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 302,
        headers: vec![("location".to_owned(), "http://evil.internal/x".to_owned())],
        body: vec![],
    });
    let (status, _, body) = fetch(f.state.clone(), &token, false, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_problem(&body, "Forbidden%20redirect", "Forbidden redirect");
    assert_eq!(f.transport.seen().len(), 1, "private hop is never fetched");
}

#[tokio::test]
async fn public_redirect_is_followed_once() {
    let f = fixture().await;
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 302,
        headers: vec![(
            "location".to_owned(),
            "https://cdn.example/other.mp4".to_owned(),
        )],
        body: vec![],
    });
    f.transport.push(ok(b"data"));
    let (status, _, body) = fetch(f.state.clone(), &token, false, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"data");
    let seen = f.transport.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].url, "https://cdn.example/other.mp4");
}

#[tokio::test]
async fn stale_upstream_maps_to_409_and_fires_the_hook() {
    for status in [401u16, 403] {
        let f = fixture().await;
        let token = mint(&f.state, MintMeta::default()).await;
        f.transport.push(UpstreamResponse {
            status,
            headers: vec![],
            body: vec![],
        });
        let (got, _, body) = fetch(f.state.clone(), &token, false, None).await;
        assert_eq!(got, StatusCode::CONFLICT, "upstream {status}");
        assert_problem(&body, "upstream_expired", "upstream_expired");
        let calls = f.stale.calls.lock().expect("calls lock");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].url, "https://cdn.example/v.mp4");
    }
}
