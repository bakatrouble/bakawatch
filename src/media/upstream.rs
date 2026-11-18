//! Media-side egress HTTP client (PLAN §1, "Egress via proxy").
//!
//! Every server-side media fetch (resolve, media proxy, HLS children, CORS
//! probe, captions, playlist preview) goes through [`upstream_client`].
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

use crate::config::ServeConfig;

/// Build the shared media egress client.
///
/// Honors the process proxy environment by default (see module docs). The
/// `config` argument is intentionally unused at the HTTP layer: reqwest reads
/// the same variables itself, in both cases.
#[must_use]
pub fn upstream_client(_config: &ServeConfig) -> reqwest::Client {
    reqwest::Client::builder()
        .build()
        .expect("default reqwest client builds with rustls")
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::upstream_client;
    use crate::config::Cli;

    fn test_config() -> crate::config::ServeConfig {
        Cli::try_parse_from(["bakasync"])
            .expect("serve defaults parse")
            .serve
    }

    #[test]
    fn builds_and_constructs_requests_without_io() {
        let client = upstream_client(&test_config());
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
        let a = upstream_client(&cfg);
        let b = upstream_client(&cfg);
        // Separate `Client` values share no connection pool.
        assert!(!std::ptr::eq(&a, &b));
    }
}
