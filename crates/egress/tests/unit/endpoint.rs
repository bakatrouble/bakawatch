use bakawatch_egress::endpoint::proxy_url;

#[test]
fn no_endpoint_before_install() {
    // This test binary never installs, so media-like callers build
    // direct clients.
    assert!(proxy_url().is_none());
}
