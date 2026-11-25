//! Key types for the in-process WS buckets and key extractors for the HTTP
//! layers built in [`crate::http`].

use std::net::{IpAddr, SocketAddr};

use axum::extract::ConnectInfo;
use http::{Request, StatusCode};
use ipnet::IpNet;
use tower_governor::{GovernorError, key_extractor::KeyExtractor};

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
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Trust `X-Forwarded-For` only from peers inside `proxies`.
    #[must_use]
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

/// Token extractor for `GET/HEAD /media/proxy/[token]` inside the `/api`
/// nest (the outer public path is `/api/media/proxy/[token]`).
///
/// Keys on the last non-empty path segment. Anything that does not look like
/// `/media/proxy/{token}` denies the request (fail-closed).
#[derive(Clone, Debug, Default)]
pub struct ProxyTokenExtractor;

impl KeyExtractor for ProxyTokenExtractor {
    type Key = String;

    fn extract<T>(&self, req: &Request<T>) -> Result<String, GovernorError> {
        const PREFIX: &str = "/media/proxy/";
        req.uri()
            .path()
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split('/').next())
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .ok_or_else(bad_key)
    }
}

/// Per-user extractor for the playlist-preview limit.
///
/// Keys on the raw value of the session cookie named `cookie_name`; the auth
/// wiring supplies the real cookie name when sessions land. A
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
