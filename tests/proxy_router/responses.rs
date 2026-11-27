//! Successful responses: header pass-through, the private cache window,
//! HEAD without a body, and TTL slides on a hit.

use axum::http::StatusCode;

use bakawatch_media::proxy::UpstreamResponse;
use bakawatch_store::repos::tokens::MintMeta;

use super::fakes::*;

#[tokio::test]
async fn successful_get_passes_headers_through_and_forwards_fetch_meta() {
    let f = fixture().await;
    let token = mint(
        &f.state,
        MintMeta {
            referer: Some("https://app.example/".to_owned()),
            ..Default::default()
        },
    )
    .await;
    f.transport.push(ok(b"bytes"));
    let (status, headers, body) = fetch(f.state.clone(), &token, false, Some("bytes=0-4")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"bytes");
    assert_eq!(headers["content-type"], "video/mp4");
    assert_eq!(headers["content-length"], "5");
    assert_eq!(headers["etag"], "\"v1\"");
    assert_eq!(headers["last-modified"], "Tue, 01 Jan 2025 00:00:00 GMT");
    assert_eq!(headers["access-control-allow-origin"], "*");
    assert_eq!(headers["cache-control"], "private, no-store");
    assert!(headers.get("set-cookie").is_none());
    let seen = f.transport.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].range.as_deref(), Some("bytes=0-4"));
    assert_eq!(seen[0].referer.as_deref(), Some("https://app.example/"));
    assert!(!seen[0].head);
    assert!(
        seen[0].user_agent.contains("Mozilla/5.0"),
        "default UA stamped"
    );
}

#[tokio::test]
async fn full_get_allows_private_sixty_second_cache() {
    let f = fixture().await;
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(ok(b"bytes"));
    let (_, headers, _) = fetch(f.state, &token, false, None).await;
    assert_eq!(
        headers["cache-control"],
        "private, max-age=60, no-transform"
    );
}

#[tokio::test]
async fn head_returns_headers_without_body() {
    let f = fixture().await;
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 200,
        headers: vec![
            ("content-type".to_owned(), "video/mp4".to_owned()),
            ("content-length".to_owned(), "999".to_owned()),
        ],
        body: vec![],
    });
    let (status, headers, body) = fetch(f.state.clone(), &token, true, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, [] as [u8; 0]);
    assert_eq!(headers["content-length"], "999");
    assert!(f.transport.seen()[0].head);
}

#[tokio::test]
async fn successful_hit_refreshes_and_keeps_dedupe() {
    let f = fixture().await;
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(ok(b"x"));
    let (status, _, _) = fetch(f.state.clone(), &token, false, None).await;
    assert_eq!(status, StatusCode::OK);
    // The hit refreshed both records through the repo (no raw TTL read
    // exists on the repo): the token still loads and the by-url index still
    // dedupes to the same token afterwards.
    let again = mint(&f.state, MintMeta::default()).await;
    assert_eq!(again, token);
}
