//! Shared fixtures: local echo/origin servers, a CONNECT client, and a fake
//! upstream proxy. Every listener binds `127.0.0.1:0`.

use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use bakawatch_egress::config::{DEFAULT_LISTEN, EgressConfig};
use bakawatch_egress::guard::{DnsLookup, DnsLookupError};

/// Budget for one test interaction; a hang fails instead of stalling.
pub(crate) const IO_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) fn config(allow: &[&str], http: Option<&str>, no_proxy: Option<&str>) -> EgressConfig {
    let allow: Vec<String> = allow.iter().map(ToString::to_string).collect();
    EgressConfig::new(DEFAULT_LISTEN, http, None, no_proxy, &allow).expect("test config")
}

/// Echo server: every byte read is written back.
pub(crate) async fn spawn_echo() -> SocketAddr {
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
pub(crate) async fn read_head(stream: &mut TcpStream) -> String {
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
pub(crate) async fn connect_via(proxy: SocketAddr, target: &str) -> (TcpStream, String) {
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
pub(crate) async fn request_via(proxy: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(proxy).await.expect("connect proxy");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    read_head(&mut stream).await
}

/// Fake upstream proxy: counts CONNECTs, dials the target, answers 200, and
/// relays. A rejection status short-circuits instead.
pub(crate) async fn spawn_upstream(reject_with: Option<u16>) -> (SocketAddr, Arc<AtomicUsize>) {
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
pub(crate) struct FakeDns(pub(crate) Vec<IpAddr>);

impl DnsLookup for FakeDns {
    fn lookup(&self, _hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        Ok(self.0.clone())
    }
}

pub(crate) fn loopback() -> IpAddr {
    IpAddr::from_str("127.0.0.1").expect("loopback parses")
}

/// Origin server: answers every request with the head it received as the
/// body, so a test can see exactly what the proxy forwarded.
pub(crate) async fn spawn_origin() -> SocketAddr {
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
pub(crate) async fn request_full(proxy: SocketAddr, request: &str) -> String {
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
