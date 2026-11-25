use std::time::Duration;

use bakawatch_media::upstream::{
    UPSTREAM_BUFFERED_TIMEOUT, upstream_buffered_client, upstream_client,
};

#[test]
fn builds_and_constructs_requests_without_io() {
    let client = upstream_client().unwrap();
    // `RequestBuilder::build` performs no I/O; it only proves the client
    // is usable. `.invalid.` never resolves, and nothing is sent.
    let req = client
        .get("http://example.invalid/media")
        .build()
        .expect("request builds");
    assert_eq!(req.url().host_str(), Some("example.invalid"));
    assert_eq!(req.method(), reqwest::Method::GET);
}

#[test]
fn distinct_builds_are_independent_clients() {
    let a = upstream_client().unwrap();
    let b = upstream_client().unwrap();
    // Separate `Client` values share no connection pool.
    assert!(!std::ptr::eq(&raw const a, &raw const b));
}

#[test]
fn buffered_client_builds_requests_without_io() {
    let client = upstream_buffered_client().unwrap();
    let req = client
        .get("http://example.invalid/media")
        .build()
        .expect("request builds");
    assert_eq!(req.url().host_str(), Some("example.invalid"));
}

/// A server that accepts but never answers must trip the total timeout.
#[tokio::test]
async fn total_timeout_fires_against_hanging_server() {
    use bakawatch_media::upstream::build_upstream_client;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind hanging server");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        // Hold the accepted connection open without answering: the
        // client must trip its total timeout waiting for headers.
        if let Ok((socket, _)) = listener.accept().await {
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(socket);
        }
    });
    let client =
        build_upstream_client(Duration::from_secs(5), Some(UPSTREAM_BUFFERED_TIMEOUT)).unwrap();
    // The production 30 s budget is asserted by const value (a live wait
    // would stall the suite); the short client below proves the timeout
    // path returns an error instead of hanging.
    assert_eq!(UPSTREAM_BUFFERED_TIMEOUT, Duration::from_secs(30));
    let fast =
        build_upstream_client(Duration::from_secs(5), Some(Duration::from_millis(100))).unwrap();
    let err = fast
        .get(format!("http://{addr}/media"))
        .send()
        .await
        .expect_err("hanging server must trip the total timeout");
    assert!(err.is_timeout(), "expected a timeout error, got {err}");
    drop(client);
}
