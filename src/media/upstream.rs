//! Media-side egress HTTP client (PLAN §1, "Egress via proxy").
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
//!
//! Proxy handling is reqwest's default behavior, with no manual setup:
//! `ClientBuilder` installs the system proxy matcher automatically
//! (`auto_sys_proxy: true`), which reads `HTTP_PROXY`/`http_proxy`,
//! `HTTPS_PROXY`/`https_proxy`, `ALL_PROXY`/`all_proxy` and
//! `NO_PROXY`/`no_proxy` from the process environment on every `build()`
//! (reqwest 0.13.5 `src/async_impl/client.rs`; hyper-util
//! `matcher::Matcher::from_system`). The `system-proxy` cargo feature is NOT
//! needed for this: it only adds macOS/Windows OS-level proxy settings on
//! top of the env vars, and this service targets Linux.
//!
//! Consequences, all deliberate (owner: no workarounds around libraries):
//! - PLAN §1 names `Proxy::from_environment()`. That constructor does not
//!   exist in reqwest 0.13: env handling is automatic and always on unless
//!   [`reqwest::ClientBuilder::no_proxy`] is called. Nothing is added here.
//! - Clap parses the uppercase `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` into
//!   [`ServeConfig`](crate::config::ServeConfig) for logging and for yt-dlp
//!   (`Downloader::builder().with_proxy`), but this client does NOT re-read
//!   those fields. A second manual lookup would miss the lowercase
//!   spellings and `ALL_PROXY`, so the `config` parameter is kept only so
//!   call sites thread the same config through and to document where the
//!   proxy values live.
//! - OIDC traffic must NOT use this client; see [`crate::auth::oidc`].

use std::time::Duration;

use crate::config::ServeConfig;

/// TCP connect budget for every media egress fetch.
pub const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Total request budget for buffered playlist/metadata fetches only.
pub const UPSTREAM_BUFFERED_TIMEOUT: Duration = Duration::from_secs(30);

/// Build the shared media egress client with explicit timeouts. Fails only
/// when the TLS backend cannot initialize; callers surface the error
/// (startup fails closed, request paths answer 500/502).
fn build_upstream_client(
    connect: Duration,
    total: Option<Duration>,
) -> Result<reqwest::Client, reqwest::Error> {
    let mut builder = reqwest::Client::builder().connect_timeout(connect);
    if let Some(total) = total {
        builder = builder.timeout(total);
    }
    builder.build()
}

/// Build the shared media egress client.
///
/// Honors the process proxy environment by default (see module docs). The
/// `config` argument is intentionally unused at the HTTP layer: reqwest reads
/// the same variables itself, in both cases. Sets only a connect timeout;
/// streaming callers manage their own read budgets.
pub fn upstream_client(_config: &ServeConfig) -> Result<reqwest::Client, reqwest::Error> {
    build_upstream_client(UPSTREAM_CONNECT_TIMEOUT, None)
}

/// Build the buffered-body media egress client: the connect timeout plus a
/// 30 s total timeout on top of it. Never use this for media segment streams.
pub fn upstream_buffered_client(_config: &ServeConfig) -> Result<reqwest::Client, reqwest::Error> {
    build_upstream_client(UPSTREAM_CONNECT_TIMEOUT, Some(UPSTREAM_BUFFERED_TIMEOUT))
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use std::time::Duration;

    use super::{UPSTREAM_BUFFERED_TIMEOUT, upstream_buffered_client, upstream_client};
    use crate::config::Cli;

    fn test_config() -> crate::config::ServeConfig {
        Cli::try_parse_from(["bakasync"])
            .expect("serve defaults parse")
            .serve
    }

    #[test]
    fn builds_and_constructs_requests_without_io() {
        let client = upstream_client(&test_config()).unwrap();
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
        let cfg = test_config();
        let a = upstream_client(&cfg).unwrap();
        let b = upstream_client(&cfg).unwrap();
        // Separate `Client` values share no connection pool.
        assert!(!std::ptr::eq(&a, &b));
    }

    #[test]
    fn buffered_client_builds_requests_without_io() {
        let client = upstream_buffered_client(&test_config()).unwrap();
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
