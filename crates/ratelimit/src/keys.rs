//! Key types for the in-process WS buckets and key extractors for the HTTP
//! layers built in [`crate::http`].

use std::net::{IpAddr, SocketAddr};

use axum::extract::ConnectInfo;
use http::{HeaderMap, Request, StatusCode};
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

    /// Resolver trusting `X-Forwarded-For` from the given entries, each a CIDR
    /// network or a bare address (a single-host network). The empty list is
    /// the trust-no-proxy default.
    ///
    /// # Errors
    /// The first entry that is neither a CIDR nor an IP address.
    pub fn from_cidrs<S: AsRef<str>>(entries: &[S]) -> Result<Self, std::net::AddrParseError> {
        let nets = entries
            .iter()
            .map(|entry| {
                let entry = entry.as_ref().trim();
                entry
                    .parse::<IpNet>()
                    .or_else(|_| entry.parse::<IpAddr>().map(IpNet::from))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::with_trusted_proxies(nets))
    }

    /// The client address for a request that arrived from socket peer `peer`
    /// with `headers`. This is the one resolution every client-IP consumer
    /// uses (governor keys, the login throttle, the local-media gate).
    ///
    /// `None` only when `peer` is a trusted proxy and `X-Forwarded-For` has no
    /// usable entry: the client cannot be identified, and callers fail closed.
    #[must_use]
    pub fn resolve(&self, peer: IpAddr, headers: &HeaderMap) -> Option<IpAddr> {
        if self.trusted_proxies.iter().any(|net| net.contains(&peer)) {
            forwarded_client_ip(headers)
        } else {
            Some(peer)
        }
    }
}

/// Socket peer address from axum's `ConnectInfo<SocketAddr>`; `None` when the
/// server was not built with connect info.
#[must_use]
pub fn peer_ip(extensions: &http::Extensions) -> Option<IpAddr> {
    extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip())
}

impl KeyExtractor for ClientIpExtractor {
    type Key = IpAddr;

    fn extract<T>(&self, req: &Request<T>) -> Result<IpAddr, GovernorError> {
        let peer = peer_ip(req.extensions()).ok_or(GovernorError::UnableToExtractKey)?;
        // A trusted proxy without a usable header denies (fail-closed) rather
        // than rate-limiting the proxy as one key.
        self.resolve(peer, req.headers()).ok_or_else(bad_key)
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
/// Leftmost entry of `X-Forwarded-For`, parsed as an IP address. The proxy in
/// front must overwrite the header, not append to a client-sent one.
fn forwarded_client_ip(headers: &HeaderMap) -> Option<IpAddr> {
    let value = headers.get("x-forwarded-for")?.to_str().ok()?;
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
