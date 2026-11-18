//! `serve_proxy` behavior: gating, redirects, 409s, headers, HLS seam.

use axum::http::StatusCode;

use super::{FakeHls, FakeRooms, fixture, mint, ok, read};
use crate::media::proxy::handler::serve_proxy;
use crate::media::proxy::mint::mint_synthetic_playlist;
use crate::media::proxy::token::MintMeta;
use crate::media::proxy::transport::UpstreamResponse;
use crate::store::conn::MEDIA_PROXY_TTL_SECS;

#[tokio::test]
async fn missing_token_is_404_with_json_for_get_and_empty_for_head() {
    let f = fixture(FakeHls::Passthrough);
    let (status, _, body) = read(serve_proxy(&f.state, "nope", false, None).await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, br#"{"error":"Proxy token expired"}"# as &[u8]);
    let (status, _, body) = read(serve_proxy(&f.state, "nope", true, None).await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.is_empty());
}

#[tokio::test]
async fn deleted_room_rejects_its_tokens_with_404() {
    let f = fixture(FakeHls::Passthrough);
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
    let (status, _, _) = read(serve_proxy(&denied, &token, false, None).await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        f.transport.seen().is_empty(),
        "no upstream fetch after room rejection"
    );
}

#[tokio::test]
async fn room_check_failure_is_fail_closed_500() {
    let f = fixture(FakeHls::Passthrough);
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
    let (status, _, _) = read(serve_proxy(&broken, &token, false, None).await).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn ssrf_recheck_blocks_a_private_redirect_target() {
    let f = fixture(FakeHls::Passthrough);
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 302,
        headers: vec![("location".to_owned(), "http://evil.internal/x".to_owned())],
        body: vec![],
    });
    let (status, _, body) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body, br#"{"error":"Forbidden redirect"}"# as &[u8]);
    assert_eq!(f.transport.seen().len(), 1, "private hop is never fetched");
}

#[tokio::test]
async fn public_redirect_is_followed_once() {
    let f = fixture(FakeHls::Passthrough);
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
    let (status, _, body) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"data");
    let seen = f.transport.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].url, "https://cdn.example/other.mp4");
}

#[tokio::test]
async fn stale_upstream_maps_to_409_and_fires_the_hook() {
    for status in [401u16, 403] {
        let f = fixture(FakeHls::Passthrough);
        let token = mint(&f.state, MintMeta::default()).await;
        f.transport.push(UpstreamResponse {
            status,
            headers: vec![],
            body: vec![],
        });
        let (got, _, body) = read(serve_proxy(&f.state, &token, false, None).await).await;
        assert_eq!(got, StatusCode::CONFLICT, "upstream {status}");
        assert_eq!(body, br#"{"error":"upstream_expired"}"# as &[u8]);
        let calls = f.stale.calls.lock().expect("calls lock");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].url, "https://cdn.example/v.mp4");
    }
}

#[tokio::test]
async fn successful_get_passes_headers_through_and_forwards_fetch_meta() {
    let f = fixture(FakeHls::Passthrough);
    let token = mint(
        &f.state,
        MintMeta {
            referer: Some("https://app.example/".to_owned()),
            ..Default::default()
        },
    )
    .await;
    f.transport.push(ok(b"bytes"));
    let (status, headers, body) =
        read(serve_proxy(&f.state, &token, false, Some("bytes=0-4".to_owned())).await).await;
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
    let f = fixture(FakeHls::Passthrough);
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(ok(b"bytes"));
    let (_, headers, _) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(
        headers["cache-control"],
        "private, max-age=60, no-transform"
    );
}

#[tokio::test]
async fn hls_body_flows_through_unchanged_until_t21() {
    let f = fixture(FakeHls::Passthrough);
    let token = mint(&f.state, MintMeta::default()).await;
    let playlist = b"#EXTM3U\n#EXT-X-VERSION:3\nseg.ts\n";
    f.transport.push(UpstreamResponse {
        status: 200,
        headers: vec![(
            "content-type".to_owned(),
            "application/vnd.apple.mpegurl".to_owned(),
        )],
        body: playlist.to_vec(),
    });
    let (status, _, body) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, playlist);
}

#[tokio::test]
async fn hls_rewrite_hook_result_is_served_when_t21_lands() {
    let f = fixture(FakeHls::Rewrite {
        body: b"#REWRITTEN\n".to_vec(),
        content_type: "application/vnd.apple.mpegurl; charset=utf-8".to_owned(),
    });
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 200,
        headers: vec![(
            "content-type".to_owned(),
            "application/vnd.apple.mpegurl".to_owned(),
        )],
        body: b"#EXTM3U\n".to_vec(),
    });
    let (status, headers, body) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"#REWRITTEN\n");
    assert_eq!(
        headers["content-type"],
        "application/vnd.apple.mpegurl; charset=utf-8"
    );
}

#[tokio::test]
async fn head_returns_headers_without_body() {
    let f = fixture(FakeHls::Passthrough);
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 200,
        headers: vec![
            ("content-type".to_owned(), "video/mp4".to_owned()),
            ("content-length".to_owned(), "999".to_owned()),
        ],
        body: vec![],
    });
    let (status, headers, body) = read(serve_proxy(&f.state, &token, true, None).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty());
    assert_eq!(headers["content-length"], "999");
    assert!(f.transport.seen()[0].head);
}

#[tokio::test]
async fn synthetic_playlist_body_is_served_without_upstream_fetch() {
    let f = fixture(FakeHls::Passthrough);
    let token = mint_synthetic_playlist(
        &f.state.tokens,
        &f.state.dns,
        &f.state.allow,
        "#EXTM3U\n#PAIRED\n".to_owned(),
        "https://anchor.example/master.m3u8",
        MintMeta {
            room_id: Some("room-1".to_owned()),
            ..Default::default()
        },
        10_000_000,
    )
    .await
    .expect("synthetic mint");
    let (status, headers, body) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"#EXTM3U\n#PAIRED\n");
    assert_eq!(
        headers["content-type"],
        "application/vnd.apple.mpegurl; charset=utf-8"
    );
    assert_eq!(headers["access-control-allow-origin"], "*");
    assert!(f.transport.seen().is_empty());
    let (status, _, head_body) = read(serve_proxy(&f.state, &token, true, None).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(head_body.is_empty());
}

#[tokio::test]
async fn synthetic_body_with_raw_uri_is_refused_fail_closed() {
    let f = fixture(FakeHls::Passthrough);
    let token = mint_synthetic_playlist(
        &f.state.tokens,
        &f.state.dns,
        &f.state.allow,
        "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",URI=\"https://cdn.example/a.m3u8\"\n"
            .to_owned(),
        "https://anchor.example/master.m3u8",
        MintMeta {
            room_id: Some("room-1".to_owned()),
            ..Default::default()
        },
        10_000_000,
    )
    .await
    .expect("synthetic mint");
    let (status, _, body) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, br#"{"error":"proxy_body_invalid"}"# as &[u8]);
    assert!(f.transport.seen().is_empty());
    let (status, _, head_body) = read(serve_proxy(&f.state, &token, true, None).await).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(head_body.is_empty());
}

#[tokio::test]
async fn successful_hit_slides_both_ttls() {
    let f = fixture(FakeHls::Passthrough);
    let token = mint(&f.state, MintMeta::default()).await;
    f.store.advance(100);
    f.transport.push(ok(b"x"));
    let (status, _, _) = read(serve_proxy(&f.state, &token, false, None).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        f.store.token_expires_at(&token),
        Some(10_100 + MEDIA_PROXY_TTL_SECS),
        "token TTL slides on hit"
    );
    // The by-url index slid too: the same token is still deduped afterwards.
    f.store.advance(MEDIA_PROXY_TTL_SECS - 200);
    let again = mint(&f.state, MintMeta::default()).await;
    assert_eq!(again, token);
}
