//! Direct CONNECT tunnels: byte relay, refusals, and injected DNS.

use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use bakawatch_egress::proxy::Proxy;

use super::harness::{FakeDns, IO_TIMEOUT, config, connect_via, loopback, spawn_echo};

#[tokio::test]
async fn direct_tunnel_relays_bytes() {
    let echo = spawn_echo().await;
    let proxy = Proxy::start(config(&["127.0.0.1"], None, None))
        .await
        .expect("start proxy");
    let (mut stream, head) = connect_via(proxy.local_addr(), &echo.to_string()).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");

    stream.write_all(b"hello").await.expect("write payload");
    let mut echoed = [0_u8; 5];
    tokio::time::timeout(IO_TIMEOUT, stream.read_exact(&mut echoed))
        .await
        .expect("echo timed out")
        .expect("echo read");
    assert_eq!(&echoed, b"hello");
}

#[tokio::test]
async fn blocked_target_is_refused() {
    let echo = spawn_echo().await;
    let proxy = Proxy::start(config(&[], None, None))
        .await
        .expect("start proxy");
    let (_stream, head) = connect_via(proxy.local_addr(), &echo.to_string()).await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    assert!(head.contains("blocked"), "{head}");
}

#[tokio::test]
async fn connect_without_port_is_refused() {
    let proxy = Proxy::start(config(&["example.com"], None, None))
        .await
        .expect("start proxy");
    let (_stream, head) = connect_via(proxy.local_addr(), "example.com").await;
    assert!(head.starts_with("HTTP/1.1 400"), "{head}");
}

#[tokio::test]
async fn allowlisted_hostname_resolves_through_the_injected_dns() {
    let echo = spawn_echo().await;
    let proxy = Proxy::start_with_dns(
        config(&["echo.test"], None, None),
        Arc::new(FakeDns(vec![loopback()])),
    )
    .await
    .expect("start proxy");
    let (mut stream, head) =
        connect_via(proxy.local_addr(), &format!("echo.test:{}", echo.port())).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    stream.write_all(b"ping").await.expect("write payload");
    let mut echoed = [0_u8; 4];
    tokio::time::timeout(IO_TIMEOUT, stream.read_exact(&mut echoed))
        .await
        .expect("echo timed out")
        .expect("echo read");
    assert_eq!(&echoed, b"ping");
}

#[tokio::test]
async fn unlisted_hostname_resolving_private_is_refused() {
    let proxy = Proxy::start_with_dns(config(&[], None, None), Arc::new(FakeDns(vec![loopback()])))
        .await
        .expect("start proxy");
    let (_stream, head) = connect_via(proxy.local_addr(), "echo.test:443").await;
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    assert!(head.contains("127.0.0.1"), "{head}");
}
