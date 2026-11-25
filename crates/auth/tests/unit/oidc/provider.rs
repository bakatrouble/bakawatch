use bakawatch_auth::oidc::provider::*;

#[test]
fn failure_codes_cover_every_variant() {
    for failure in [
        OidcFailure::BadConfig("X"),
        OidcFailure::Discovery("d".to_owned()),
        OidcFailure::Exchange("e".to_owned()),
        OidcFailure::MissingIdToken,
        OidcFailure::InvalidToken("t".to_owned()),
    ] {
        assert_ne!(failure.code(), "");
    }
}

#[test]
fn adapter_builds_over_no_proxy_client() {
    // The adapter holds a usable client; no I/O is performed.
    let adapter = NoProxyAdapter::new().unwrap();
    let req = adapter
        .client
        .get("http://idp.invalid/.well-known/openid-configuration")
        .build()
        .expect("request builds");
    assert_eq!(
        req.url().host_str(),
        Some("idp.invalid"),
        "request targets the IdP directly"
    );
}
