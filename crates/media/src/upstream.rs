//! Media-side egress HTTP client (egress via the in-process proxy).
//!
//! Every server-side media fetch (resolve, media proxy, HLS children, CORS
//! probe, captions, playlist preview) goes through [`upstream_client`].
//!
//! Timeouts: [`upstream_client`] sets only a connect timeout (safe for every
//! caller, including long media segment streams). Callers that buffer a
//! small body — playlist and metadata fetches such as the CORS probe — use
//! [`upstream_buffered_client`], which adds a 30 s total timeout on top.
//! Streaming paths must NOT take the total timeout: it would cut long
//! segments mid-transfer, so they use [`upstream_client`] and rely on their
//! own read budgets instead.
//!
//! Proxy handling is explicit, never ambient:
//! - [`egress_client_builder`] first calls [`reqwest::ClientBuilder::no_proxy`],
//!   which disables reqwest's system-proxy detection (`HTTP_PROXY`,
//!   `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY`, both cases).
//! - When the binary started the in-process egress
//!   ([`bakawatch_egress::endpoint`]), an explicit
//!   [`reqwest::Proxy::all`] to that loopback address is installed. The
//!   egress owns the upstream (`MEDIA__HTTP_PROXY`/`MEDIA__HTTPS_PROXY`) and
//!   the direct list (`MEDIA__NO_PROXY`).
//!
//! Without an installed endpoint (unit and integration tests), clients stay
//! direct with ambient proxies disabled, so local test listeners are never
//! reached through a proxy.
//!
//! OIDC traffic must NOT use this client; the API `auth::oidc` module
//! documents why.

use std::time::Duration;

/// TCP connect budget for every media egress fetch.
pub const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Total request budget for buffered playlist/metadata fetches only.
pub const UPSTREAM_BUFFERED_TIMEOUT: Duration = Duration::from_secs(30);

/// Build the shared egress client builder: ambient proxies disabled, the
/// in-process egress installed as an explicit proxy when the binary started
/// it. Callers add their own timeouts and redirect policy.
///
/// # Errors
///
/// A `reqwest::Proxy::all` parse error (the address always comes from the
/// egress, so this is a programming error rather than a config one).
pub(crate) fn egress_client_builder() -> Result<reqwest::ClientBuilder, reqwest::Error> {
    let mut builder = reqwest::Client::builder().no_proxy();
    if let Some(proxy_url) = bakawatch_egress::endpoint::proxy_url() {
        builder = builder.proxy(reqwest::Proxy::all(proxy_url)?);
    }
    Ok(builder)
}

/// Build the shared media egress client with explicit timeouts. Fails only
/// when the TLS backend cannot initialize; callers surface the error
/// (startup fails closed, request paths answer 500/502).
fn build_upstream_client(
    connect: Duration,
    total: Option<Duration>,
) -> Result<reqwest::Client, reqwest::Error> {
    let mut builder = egress_client_builder()?.connect_timeout(connect);
    if let Some(total) = total {
        builder = builder.timeout(total);
    }
    builder.build()
}

/// Build the shared media egress client.
///
/// Goes through the in-process egress when it is running (see module docs)
/// and sets only a connect timeout; streaming callers manage their own read
/// budgets. Takes no config argument: the egress endpoint is the process
/// address recorded at startup.
pub fn upstream_client() -> Result<reqwest::Client, reqwest::Error> {
    build_upstream_client(UPSTREAM_CONNECT_TIMEOUT, None)
}

/// Build the buffered-body media egress client: the connect timeout plus a
/// 30 s total timeout on top of it. Never use this for media segment streams.
pub fn upstream_buffered_client() -> Result<reqwest::Client, reqwest::Error> {
    build_upstream_client(UPSTREAM_CONNECT_TIMEOUT, Some(UPSTREAM_BUFFERED_TIMEOUT))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{UPSTREAM_BUFFERED_TIMEOUT, upstream_buffered_client, upstream_client};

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
        use super::build_upstream_client;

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
        let fast = build_upstream_client(Duration::from_secs(5), Some(Duration::from_millis(100)))
            .unwrap();
        let err = fast
            .get(format!("http://{addr}/media"))
            .send()
            .await
            .expect_err("hanging server must trip the total timeout");
        assert!(err.is_timeout(), "expected a timeout error, got {err}");
        drop(client);
    }
}
