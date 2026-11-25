//! Plain-HTTP requests: absolute-form forwarding, upstream chaining, and
//! `no_proxy` bypass.

use bakawatch_egress::proxy::Proxy;

use super::harness::{config, request_full, request_via, spawn_origin};

#[tokio::test]
async fn absolute_http_get_is_forwarded_in_origin_form() {
    let origin = spawn_origin().await;
    let proxy = Proxy::start(config(&["127.0.0.1"], None, None))
        .await
        .expect("start proxy");
    let response = request_full(
        proxy.local_addr(),
        &format!(
            "GET http://127.0.0.1:{port}/file.mp4?x=1 HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\nProxy-Connection: keep-alive\r\n\
             Connection: close\r\n\r\n",
            port = origin.port()
        ),
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    // The origin saw origin-form, and the proxy-only header was stripped.
    assert!(
        response.contains("GET /file.mp4?x=1 HTTP/1.1"),
        "{response}"
    );
    assert!(
        !response.to_ascii_lowercase().contains("proxy-connection"),
        "{response}"
    );
}

#[tokio::test]
async fn absolute_http_to_a_blocked_address_is_refused() {
    let origin = spawn_origin().await;
    let proxy = Proxy::start(config(&[], None, None))
        .await
        .expect("start proxy");
    let head = request_via(
        proxy.local_addr(),
        &format!(
            "GET http://127.0.0.1:{}/ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            origin.port()
        ),
    )
    .await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
}

#[tokio::test]
async fn absolute_https_and_origin_form_are_refused() {
    let proxy = Proxy::start(config(&["127.0.0.1"], None, None))
        .await
        .expect("start proxy");
    let https = request_via(
        proxy.local_addr(),
        "GET https://127.0.0.1/ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    )
    .await;
    assert!(https.starts_with("HTTP/1.1 400"), "{https}");
    assert!(https.contains("CONNECT"), "{https}");

    let origin_form = request_via(proxy.local_addr(), "GET /x HTTP/1.1\r\nHost: a\r\n\r\n").await;
    assert!(origin_form.starts_with("HTTP/1.1 400"), "{origin_form}");
}

#[tokio::test]
async fn absolute_http_chains_through_the_upstream_with_credentials() {
    // The echo origin plays the upstream proxy: it answers with the head it received.
    let upstream = spawn_origin().await;
    let upstream_url = format!("http://user:pw@127.0.0.1:{}", upstream.port());
    let proxy = Proxy::start(config(&["127.0.0.1"], Some(&upstream_url), None))
        .await
        .expect("start proxy");
    let response = request_full(
        proxy.local_addr(),
        "GET http://127.0.0.1/file.mp4?x=1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\
         Proxy-Connection: keep-alive\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    // The upstream receives the absolute URI, credentials, and no hop headers.
    assert!(
        response.contains("GET http://127.0.0.1/file.mp4?x=1 HTTP/1.1"),
        "{response}"
    );
    let lower = response.to_ascii_lowercase();
    assert!(lower.contains("proxy-authorization: basic "), "{response}");
    assert!(!lower.contains("proxy-connection"), "{response}");
}

#[tokio::test]
async fn absolute_http_with_a_dead_upstream_is_bad_gateway() {
    let proxy = Proxy::start(config(&["127.0.0.1"], Some("http://127.0.0.1:9"), None))
        .await
        .expect("start proxy");
    let response = request_full(
        proxy.local_addr(),
        "GET http://127.0.0.1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 502"), "{response}");
    assert!(response.contains("upstream proxy"), "{response}");
}

#[tokio::test]
async fn no_proxy_host_is_forwarded_directly_for_plain_http() {
    let origin = spawn_origin().await;
    // The upstream is dead, so a chained request would fail; no_proxy must bypass it.
    let proxy = Proxy::start(config(
        &["127.0.0.1"],
        Some("http://127.0.0.1:9"),
        Some("127.0.0.1"),
    ))
    .await
    .expect("start proxy");
    let response = request_full(
        proxy.local_addr(),
        &format!(
            "GET http://127.0.0.1:{}/direct.mp4 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            origin.port()
        ),
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("GET /direct.mp4 HTTP/1.1"), "{response}");
}
