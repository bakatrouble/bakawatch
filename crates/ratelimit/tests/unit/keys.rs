use axum::extract::ConnectInfo;
use http::Request;
use tower_governor::key_extractor::KeyExtractor;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use bakawatch_ratelimit::keys::*;

fn ip_request(path: &str, peer: IpAddr) -> Request<()> {
    let mut req = Request::builder().uri(path).body(()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 3000)));
    req
}

#[test]
fn client_ip_uses_peer_by_default() {
    let req = ip_request("/", IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)));
    let key = ClientIpExtractor::new().extract(&req).unwrap();
    assert_eq!(key, IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)));
}

#[test]
fn client_ip_ignores_forwarded_header_unless_proxy_trusted() {
    let mut req = ip_request("/", IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)));
    req.headers_mut()
        .insert("x-forwarded-for", "203.0.113.9".parse().unwrap());
    let key = ClientIpExtractor::new().extract(&req).unwrap();
    assert_eq!(key, IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)));
}

#[test]
fn client_ip_trusts_forwarded_header_from_trusted_proxy() {
    let proxy = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    let mut req = ip_request("/", proxy);
    req.headers_mut()
        .insert("x-forwarded-for", "203.0.113.9, 10.0.0.2".parse().unwrap());
    let extractor =
        ClientIpExtractor::with_trusted_proxies(vec!["10.0.0.0/8".parse().unwrap()]);
    let key = extractor.extract(&req).unwrap();
    assert_eq!(key, "203.0.113.9".parse::<IpAddr>().unwrap());
}

#[test]
fn client_ip_denies_without_socket_info() {
    let req = Request::builder().uri("/").body(()).unwrap();
    assert!(ClientIpExtractor::new().extract(&req).is_err());
}

#[test]
fn proxy_token_extracts_last_segment() {
    let req = Request::builder()
        .uri("/media/proxy/abc123")
        .body(())
        .unwrap();
    assert_eq!(
        ProxyTokenExtractor.extract(&req).unwrap(),
        "abc123".to_owned()
    );
}

#[test]
fn proxy_token_rejects_other_paths() {
    for path in ["/media/proxy/", "/media/check", "/"] {
        let req = Request::builder().uri(path).body(()).unwrap();
        assert!(ProxyTokenExtractor.extract(&req).is_err(), "{path}");
    }
}

#[test]
fn session_user_extracts_named_cookie() {
    let mut req = Request::builder().uri("/").body(()).unwrap();
    req.headers_mut()
        .insert("cookie", "other=1; sid=abc-123".parse().unwrap());
    let key = SessionUserExtractor::new("sid").extract(&req).unwrap();
    assert_eq!(key, "abc-123".to_owned());
}

#[test]
fn session_user_denies_missing_cookie() {
    let req = Request::builder().uri("/").body(()).unwrap();
    assert!(SessionUserExtractor::new("sid").extract(&req).is_err());
}
