//! Egress settings, filled from the media args by the binary.
//!
//! `MEDIA__HTTP_PROXY` / `MEDIA__HTTPS_PROXY` name the upstream proxy the
//! egress forwards its CONNECT tunnels to (they are no longer read by the
//! HTTP clients themselves). `MEDIA__NO_PROXY` lists hosts the egress dials
//! directly, bypassing that upstream. `MEDIA__EGRESS_LISTEN` is the loopback
//! address the in-process proxy binds.

use std::net::SocketAddr;
use std::str::FromStr;

use thiserror::Error;
use url::{Host, Url};

use crate::guard::{AllowList, AllowListError};
use crate::proxy::no_proxy::NoProxy;

/// Default egress bind: loopback, any free port.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:0";

/// One upstream HTTP proxy: authority and the optional Basic credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamProxy {
    /// `host:port` (bracketed IPv6), resolved when the tunnel is opened.
    pub authority: String,
    /// Pre-rendered `Proxy-Authorization` value, when the URL carried a user.
    pub authorization: Option<String>,
}

impl UpstreamProxy {
    /// Parse `http://[user:password@]host:port` (scheme optional, port
    /// required). Anything else is a startup error rather than a silent
    /// direct fallback. `https://` upstreams are not supported: the tunnel
    /// is a plain HTTP CONNECT.
    pub fn parse(raw: &str) -> Result<Option<Self>, ConfigError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let with_scheme = if trimmed.contains("://") {
            trimmed.to_owned()
        } else {
            format!("http://{trimmed}")
        };
        let url = Url::parse(&with_scheme)
            .map_err(|_| ConfigError::InvalidUpstream(redacted(trimmed)))?;
        if url.scheme() != "http" {
            return Err(ConfigError::UnsupportedUpstreamScheme(
                redacted(trimmed),
                url.scheme().to_owned(),
            ));
        }
        let host = url
            .host()
            .ok_or_else(|| ConfigError::InvalidUpstream(redacted(trimmed)))?;
        let port = url
            .port()
            .ok_or_else(|| ConfigError::InvalidUpstream(redacted(trimmed)))?;
        let authority = match host {
            Host::Ipv4(v4) => format!("{v4}:{port}"),
            Host::Ipv6(v6) => format!("[{v6}]:{port}"),
            Host::Domain(domain) => format!("{domain}:{port}"),
        };
        let username = url.username();
        let authorization = if username.is_empty() {
            None
        } else {
            Some(basic_authorization(
                username,
                url.password().unwrap_or_default(),
            ))
        };
        Ok(Some(Self {
            authority,
            authorization,
        }))
    }
}

/// `Basic` header value for a proxy URL's `user:password`.
fn basic_authorization(username: &str, password: &str) -> String {
    use base64::Engine as _;
    let encoded =
        base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
    format!("Basic {encoded}")
}

/// Drop any `user:password@` before a value reaches a log or an error.
fn redacted(raw: &str) -> String {
    match raw.rsplit_once('@') {
        Some((_, rest)) => format!("***@{rest}"),
        None => raw.to_owned(),
    }
}

/// Egress settings error, reported at startup (fail closed).
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    /// `MEDIA__EGRESS_LISTEN` is not a loopback socket address.
    #[error("MEDIA__EGRESS_LISTEN {0:?} is not a loopback socket address")]
    ListenNotLoopback(String),
    /// An upstream proxy value is not `http://host:port`.
    #[error(
        "upstream proxy {0:?} is not a valid http proxy URL (expected http://[user:password@]host:port)"
    )]
    InvalidUpstream(String),
    /// An upstream proxy uses a scheme the plain CONNECT tunnel cannot use.
    #[error("upstream proxy {0:?} uses scheme {1:?}; only http:// upstream proxies are supported")]
    UnsupportedUpstreamScheme(String, String),
    /// A `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` entry is malformed.
    #[error("invalid MEDIA__PROXY_ALLOW_PRIVATE_HOSTS: {0}")]
    AllowList(#[from] AllowListError),
}

/// Validated egress settings: bind address, upstream proxies, direct list,
/// and the SSRF allowlist.
#[derive(Debug, Clone)]
pub struct EgressConfig {
    /// Loopback address the proxy binds.
    pub listen: SocketAddr,
    /// Upstream proxy for non-443 targets (and the fallback for 443).
    pub upstream_http: Option<UpstreamProxy>,
    /// Upstream proxy for 443 targets (and the fallback for other ports).
    pub upstream_https: Option<UpstreamProxy>,
    /// Hosts that bypass the upstream.
    pub no_proxy: NoProxy,
    /// Private-host exemptions for the guard.
    pub allow: AllowList,
}

impl EgressConfig {
    /// Validate the egress settings.
    ///
    /// # Errors
    ///
    /// A non-loopback bind address, a malformed or unsupported upstream
    /// proxy URL, or a malformed allowlist entry.
    // `http_proxy`/`https_proxy` mirror the two setting names exactly.
    #[allow(
        clippy::similar_names,
        reason = "http and https proxy settings are named after their protocols"
    )]
    pub fn new(
        listen: &str,
        http_proxy: Option<&str>,
        https_proxy: Option<&str>,
        no_proxy: Option<&str>,
        allow_entries: &[String],
    ) -> Result<Self, ConfigError> {
        let listen = SocketAddr::from_str(listen.trim())
            .map_err(|_| ConfigError::ListenNotLoopback(listen.to_owned()))?;
        if !listen.ip().is_loopback() {
            return Err(ConfigError::ListenNotLoopback(listen.to_string()));
        }
        let upstream_http = http_proxy.map_or(Ok(None), UpstreamProxy::parse)?;
        let upstream_https = https_proxy.map_or(Ok(None), UpstreamProxy::parse)?;
        Ok(Self {
            listen,
            upstream_http,
            upstream_https,
            no_proxy: NoProxy::parse(no_proxy),
            allow: AllowList::from_entries(allow_entries)?,
        })
    }

    /// The upstream proxy for a target port: `MEDIA__HTTPS_PROXY` for 443,
    /// `MEDIA__HTTP_PROXY` otherwise, each falling back to the other.
    #[must_use]
    pub fn upstream_for(&self, port: u16) -> Option<&UpstreamProxy> {
        if port == 443 {
            self.upstream_https.as_ref().or(self.upstream_http.as_ref())
        } else {
            self.upstream_http.as_ref().or(self.upstream_https.as_ref())
        }
    }
}
