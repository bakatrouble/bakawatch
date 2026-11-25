use bakawatch_auth::oidc::oidc_client;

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
