//! OIDC HTTP client (PLAN §1, "OIDC bypasses the proxy").
//!
//! All OIDC traffic (discovery, token exchange, JWKS, userinfo) must use
//! [`oidc_client`], built with [`reqwest::ClientBuilder::no_proxy`], so it
//! never touches `HTTP(S)_PROXY` regardless of the process environment.
//! Verified against reqwest 0.13.5 source (`src/async_impl/client.rs`):
//! `no_proxy()` clears the proxy list and sets `auto_sys_proxy = false`, so
//! the env-reading system matcher is never installed.
//!
//! This is a different builder from
//! [`upstream_client`](crate::media::upstream::upstream_client): the two
//! clients share no configuration or connection pool.
//!
//! The `openidconnect` crate itself is NOT added here (that is task A02).
//! Dependency-graph note for A02: `openidconnect 4.1.0` depends on
//! `oauth2 5.0.0`, whose `reqwest` dependency is version `0.12`
//! (oauth2 5.0.0 `Cargo.toml`: `[dependencies.reqwest] version = "0.12"`).
//! Our media client uses reqwest `0.13`, so adding `openidconnect` later
//! will carry two reqwest copies (0.12 for OIDC, 0.13 for media). PLAN §1
//! explicitly accepts this; the OIDC `reqwest::Client` built here is for
//! direct use and for whatever async HTTP client A02 wires up.

/// Build the proxy-bypassing client for OIDC traffic.
///
/// Takes no config: bypassing the proxy is unconditional by design. Fails
/// only when the TLS backend cannot initialize (fail-closed at startup or
/// per request); callers surface the error instead of panicking.
pub fn oidc_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder().no_proxy().build()
}

#[cfg(test)]
mod tests {
    use super::oidc_client;

    #[test]
    fn builds_and_constructs_requests_without_io() {
        let client = oidc_client().unwrap();
        // `RequestBuilder::build` performs no I/O; it only proves the client
        // is usable. Nothing is sent.
        let req = client
            .get("http://idp.invalid/.well-known/openid-configuration")
            .build()
            .expect("request builds");
        assert_eq!(
            req.url().host_str(),
            Some("idp.invalid"),
            "request targets the IdP directly"
        );
    }

    #[test]
    fn no_proxy_guarantee_rests_on_builder_call() {
        // reqwest 0.13 exposes no proxy introspection: `Client` has no getter
        // for its proxy list, and its `Debug` impl does not report proxy
        // state. The bypass guarantee therefore rests on the `.no_proxy()`
        // call in `oidc_client`, verified against reqwest 0.13.5 source
        // (`src/async_impl/client.rs`, `ClientBuilder::no_proxy` clears
        // `proxies` and disables `auto_sys_proxy`). This test pins the
        // constructor path: the client must build and stay request-capable
        // with no proxy configuration applied afterwards.
        let client = oidc_client().unwrap();
        let req = client
            .post("http://idp.invalid/token")
            .build()
            .expect("request builds");
        assert_eq!(req.method(), reqwest::Method::POST);
    }
}
