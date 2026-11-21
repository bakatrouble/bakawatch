//! Rate-limit key types and `tower-governor` key extractors.
//!
//! [`RoomUser`] keys the in-process WS buckets ([`crate::api::ws`], T09). The three
//! extractor structs key the HTTP layers built in [`crate::ratelimit::http`].

use std::net::{IpAddr, SocketAddr};

use axum::extract::ConnectInfo;
use http::{Request, StatusCode};
use ipnet::IpNet;
use tower_governor::{GovernorError, key_extractor::KeyExtractor};

/// Key for the per-`(room, user)` WS buckets (PLAN §2.7).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoomUser {
    /// Room id (slug).
    pub room: String,
    /// User id (or anonymous identity id).
    pub user: String,
}

impl RoomUser {
    /// Build a key from a room id and a user id.
    pub fn new(room: impl Into<String>, user: impl Into<String>) -> Self {
        Self {
            room: room.into(),
            user: user.into(),
        }
    }
}

/// Client-IP extractor for the per-IP HTTP limits.
///
/// **IP extraction rule:** the key is the socket peer address from axum's
/// `ConnectInfo<SocketAddr>`. `X-Forwarded-For` is ignored unless the peer
/// address itself is inside [`ClientIpExtractor::with_trusted_proxies`]:
/// only then is the leftmost `X-Forwarded-For` entry used, and an absent or
/// unparseable header denies the request. Requests without socket info are
/// denied (fail-closed).
#[derive(Clone, Debug, Default)]
pub struct ClientIpExtractor {
    trusted_proxies: Vec<IpNet>,
}

impl ClientIpExtractor {
    /// Trust no proxy: always key on the socket peer address.
    pub fn new() -> Self {
        Self::default()
    }

    /// Trust `X-Forwarded-For` only from peers inside `proxies`.
    pub fn with_trusted_proxies(proxies: Vec<IpNet>) -> Self {
        Self {
            trusted_proxies: proxies,
        }
    }
}

impl KeyExtractor for ClientIpExtractor {
    type Key = IpAddr;

    fn extract<T>(&self, req: &Request<T>) -> Result<IpAddr, GovernorError> {
        let peer = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip())
            .ok_or(GovernorError::UnableToExtractKey)?;
        if self.trusted_proxies.iter().any(|net| net.contains(&peer)) {
            // Trusted proxy but no usable header: the client cannot be
            // identified, so deny rather than rate-limit the proxy as one key.
            forwarded_client_ip(req).ok_or_else(bad_key)
        } else {
            Ok(peer)
        }
    }
}

/// Client-caused key failure: malformed key material denies with 400
/// (still fail-closed: the request is never served).
fn bad_key() -> GovernorError {
    GovernorError::Other {
        code: StatusCode::BAD_REQUEST,
        msg: None,
        headers: None,
    }
}
/// Leftmost entry of `X-Forwarded-For`, parsed as an IP address.
fn forwarded_client_ip<T>(req: &Request<T>) -> Option<IpAddr> {
    let value = req.headers().get("x-forwarded-for")?.to_str().ok()?;
    value.split(',').next()?.trim().parse().ok()
}

/// Token extractor for `GET/HEAD /api/media/proxy/[token]` (PLAN §2.2).
///
/// Keys on the last non-empty path segment. Anything that does not look like
/// `/api/media/proxy/{token}` denies the request (fail-closed).
#[derive(Clone, Debug, Default)]
pub struct ProxyTokenExtractor;

impl KeyExtractor for ProxyTokenExtractor {
    type Key = String;

    fn extract<T>(&self, req: &Request<T>) -> Result<String, GovernorError> {
        const PREFIX: &str = "/api/media/proxy/";
        req.uri()
            .path()
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split('/').next())
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .ok_or_else(bad_key)
    }
}

/// Per-user extractor for the playlist-preview limit (PLAN §2.7).
///
/// Keys on the raw value of the session cookie named `cookie_name`; the auth
/// wiring (T-auth) supplies the real cookie name when sessions land. A
/// missing or empty cookie denies the request (fail-closed).
#[derive(Clone, Debug)]
pub struct SessionUserExtractor {
    cookie_name: String,
}

impl SessionUserExtractor {
    /// Key on the session cookie named `cookie_name`.
    pub fn new(cookie_name: impl Into<String>) -> Self {
        Self {
            cookie_name: cookie_name.into(),
        }
    }
}

impl KeyExtractor for SessionUserExtractor {
    type Key = String;

    fn extract<T>(&self, req: &Request<T>) -> Result<String, GovernorError> {
        for raw in req.headers().get_all("cookie") {
            let cookies = raw.to_str().map_err(|_| bad_key())?;
            for pair in cookies.split(';') {
                let pair = pair.trim();
                if let Some((name, value)) = pair.split_once('=')
                    && name.trim() == self.cookie_name
                    && !value.trim().is_empty()
                {
                    return Ok(value.trim().to_owned());
                }
            }
        }
        Err(bad_key())
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::*;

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
            .uri("/api/media/proxy/abc123")
            .body(())
            .unwrap();
        assert_eq!(
            ProxyTokenExtractor.extract(&req).unwrap(),
            "abc123".to_owned()
        );
    }

    #[test]
    fn proxy_token_rejects_other_paths() {
        for path in ["/api/media/proxy/", "/api/media/check", "/"] {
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
}
