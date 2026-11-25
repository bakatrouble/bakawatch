//! CONNECT tunnels through a configured upstream proxy, its rejections, and
//! the `no_proxy` bypass.

use std::sync::atomic::Ordering;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use bakawatch_egress::proxy::Proxy;

use super::harness::{IO_TIMEOUT, config, connect_via, spawn_echo, spawn_upstream};

#[tokio::test]
async fn configured_upstream_carries_the_tunnel() {
    let echo = spawn_echo().await;
    let (upstream, connects) = spawn_upstream(None).await;
    let proxy = Proxy::start(config(
        &["127.0.0.1"],
        Some(&format!("http://{upstream}")),
        None,
    ))
    .await
    .expect("start proxy");
    let (mut stream, head) = connect_via(proxy.local_addr(), &echo.to_string()).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    stream.write_all(b"through").await.expect("write payload");
    let mut echoed = [0_u8; 7];
    tokio::time::timeout(IO_TIMEOUT, stream.read_exact(&mut echoed))
        .await
        .expect("echo timed out")
        .expect("echo read");
    assert_eq!(&echoed, b"through");
    assert_eq!(connects.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn no_proxy_host_bypasses_the_upstream() {
    let echo = spawn_echo().await;
    let (upstream, connects) = spawn_upstream(None).await;
    let proxy = Proxy::start(config(
        &["127.0.0.1"],
        Some(&format!("http://{upstream}")),
        Some("127.0.0.1"),
    ))
    .await
    .expect("start proxy");
    let (mut stream, head) = connect_via(proxy.local_addr(), &echo.to_string()).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    stream.write_all(b"direct").await.expect("write payload");
    let mut echoed = [0_u8; 6];
    tokio::time::timeout(IO_TIMEOUT, stream.read_exact(&mut echoed))
        .await
        .expect("echo timed out")
        .expect("echo read");
    assert_eq!(&echoed, b"direct");
    assert_eq!(connects.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn upstream_rejection_becomes_bad_gateway() {
    let (upstream, connects) = spawn_upstream(Some(407)).await;
    let proxy = Proxy::start(config(
        &["127.0.0.1"],
        Some(&format!("http://{upstream}")),
        None,
    ))
    .await
    .expect("start proxy");
    let (_stream, head) = connect_via(proxy.local_addr(), "127.0.0.1:9").await;
    assert!(head.starts_with("HTTP/1.1 502"), "{head}");
    assert!(head.contains("407"), "{head}");
    assert_eq!(connects.load(Ordering::SeqCst), 1);
}
