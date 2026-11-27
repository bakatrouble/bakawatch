//! OIDC HTTP client ("OIDC bypasses the proxy").
//!
//! All OIDC traffic (discovery, token exchange, JWKS, userinfo) must use
//! [`oidc_client`], built with [`reqwest::ClientBuilder::no_proxy`], so it
//! never touches `HTTP(S)_PROXY` regardless of the process environment.
//! Verified against reqwest 0.13.5 source (`src/async_impl/client.rs`):
//! `no_proxy()` clears the proxy list and sets `auto_sys_proxy = false`, so
//! the env-reading system matcher is never installed.
//!
//! This is a different builder from
//! [`build_upstream_client`](bakawatch_media::upstream::build_upstream_client): the two
//! clients share no configuration or connection pool.
//!

pub mod complete;
pub mod flow;
pub mod link;
pub mod provider;

/// Build the proxy-bypassing client for OIDC traffic.
///
/// Takes no config: bypassing the proxy is unconditional by design. Fails
/// only when the TLS backend cannot initialize (fail-closed at startup or
/// per request); callers surface the error instead of panicking.
pub fn oidc_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder().no_proxy().build()
}
