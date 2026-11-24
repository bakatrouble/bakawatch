//! Real-socket tests for the CONNECT proxy: literal-IP targets, a local
//! CONNECT client, a fake upstream proxy, and an injected DNS.
//!
//! Every listener binds `127.0.0.1:0`; nothing resolves outside the fakes.

use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::Proxy;
use crate::config::{DEFAULT_LISTEN, EgressConfig};
use crate::guard::{DnsLookup, DnsLookupError};

/// Budget for one test interaction; a hang fails instead of stalling.
const IO_TIMEOUT: Duration = Duration::from_secs(10);

fn config(allow: &[&str], http: Option<&str>, no_proxy: Option<&str>) -> EgressConfig {
    let allow: Vec<String> = allow.iter().map(ToString::to_string).collect();
    EgressConfig::new(DEFAULT_LISTEN, http, None, no_proxy, &allow).expect("test config")
}

/// Echo server: every byte read is written back.
async fn spawn_echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind echo");
    let addr = listener.local_addr().expect("echo addr");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    addr
}

/// Read one HTTP head (through the blank line) from a socket.
async fn read_head(stream: &mut TcpStream) -> String {
    let mut collected = Vec::new();
    let mut chunk = [0_u8; 512];
    loop {
        let read = tokio::time::timeout(IO_TIMEOUT, stream.read(&mut chunk))
            .await
            .expect("head read timed out")
            .expect("head read");
        if read == 0 {
            break;
        }
        collected.extend_from_slice(&chunk[..read]);
        if collected.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        assert!(collected.len() < 16 * 1024, "head too large");
    }
    String::from_utf8_lossy(&collected).into_owned()
}

/// A local CONNECT client: write the request head, return the head response.
async fn connect_via(proxy: SocketAddr, target: &str) -> (TcpStream, String) {
    let mut stream = TcpStream::connect(proxy).await.expect("connect proxy");
    let request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write CONNECT");
    let head = read_head(&mut stream).await;
    (stream, head)
}

/// Send one raw request and return the head response.
async fn request_via(proxy: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(proxy).await.expect("connect proxy");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    read_head(&mut stream).await
}

/// Fake upstream proxy: counts CONNECTs, dials the target, answers 200, and
/// relays. A rejection status short-circuits instead.
async fn spawn_upstream(reject_with: Option<u16>) -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind upstream");
    let addr = listener.local_addr().expect("upstream addr");
    let connects = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&connects);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let counter = Arc::clone(&counter);
            tokio::spawn(async move {
                let head = read_head(&mut stream).await;
                let target = head
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .expect("CONNECT authority")
                    .to_owned();
                if let Some(status) = reject_with {
                    counter.fetch_add(1, Ordering::SeqCst);
                    let response = format!("HTTP/1.1 {status} Nope\r\nContent-Length: 0\r\n\r\n");
                    let _ = stream.write_all(response.as_bytes()).await;
                    return;
                }
                counter.fetch_add(1, Ordering::SeqCst);
                let mut target_stream = TcpStream::connect(&target).await.expect("dial target");
                stream
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .await
                    .expect("write 200");
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut target_stream).await;
            });
        }
    });
    (addr, connects)
}

/// Fake DNS answering every name with the same addresses.
struct FakeDns(Vec<IpAddr>);

impl DnsLookup for FakeDns {
    fn lookup(&self, _hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        Ok(self.0.clone())
    }
}

fn loopback() -> IpAddr {
    IpAddr::from_str("127.0.0.1").expect("loopback parses")
}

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

/// Origin server: answers every request with the head it received as the
/// body, so a test can see exactly what the proxy forwarded.
async fn spawn_origin() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind origin");
    let addr = listener.local_addr().expect("origin addr");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let head = read_head(&mut stream).await;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{head}",
                    head.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    addr
}

/// Send one raw request and read the whole response until the proxy closes.
async fn request_full(proxy: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(proxy).await.expect("connect proxy");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut collected = Vec::new();
    tokio::time::timeout(IO_TIMEOUT, stream.read_to_end(&mut collected))
        .await
        .expect("response timed out")
        .expect("read response");
    String::from_utf8_lossy(&collected).into_owned()
}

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
