//! Upstream chaining: forward CONNECT tunnels and plain-HTTP requests to a configured HTTP proxy.
//!
//! The upstream proxy resolves the target name, so the guard's address pin
//! does not apply on this path. The guard still resolves the target and
//! refuses blocked names before this runs; `docs/configuration.md` records
//! the residual gap (the upstream may resolve differently).
//!
//! Only `http://` upstreams are supported: the CONNECT tunnel to the
//! upstream is plain TCP, and a TLS-wrapped upstream proxy is a different
//! transport. `config::UpstreamProxy::parse` rejects an `https://` value at
//! startup rather than speaking plaintext to a TLS port.

use std::time::Duration;

use http::header::{HOST, HeaderValue, PROXY_AUTHORIZATION};
use http::{Method, Request, Response, StatusCode};
use http_body_util::Empty;
use hyper::body::{Bytes, Incoming};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use thiserror::Error;
use tokio::net::TcpStream;

use crate::config::UpstreamProxy;

use super::forward::prepare_headers;

/// Budget for the TCP connect and for the CONNECT handshake with the
/// upstream proxy.
pub const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(5);

/// Upstream chaining failures (reported to the client as 502).
#[derive(Debug, Error)]
pub enum UpstreamError {
    /// The TCP connect or the handshake did not finish in time.
    #[error("upstream proxy timed out")]
    Timeout,
    /// The TCP connect to the upstream proxy failed.
    #[error("upstream proxy connect failed: {0}")]
    Connect(#[source] std::io::Error),
    /// The HTTP/1 handshake with the upstream proxy failed.
    #[error("upstream proxy handshake failed: {0}")]
    Handshake(String),
    /// Sending the CONNECT request failed.
    #[error("upstream proxy request failed: {0}")]
    Request(String),
    /// The upstream proxy answered the CONNECT with a non-2xx status.
    #[error("upstream proxy rejected CONNECT with {0}")]
    Rejected(StatusCode),
    /// The upstream proxy did not hand over the tunnel.
    #[error("upstream proxy tunnel upgrade failed: {0}")]
    Upgrade(String),
}

/// Open a tunnel to `host:port` through `upstream`.
///
/// # Errors
///
/// See [`UpstreamError`]. The returned I/O is the upgraded tunnel, already
/// past the upstream's `200` response.
pub async fn tunnel(
    upstream: &UpstreamProxy,
    host: &str,
    port: u16,
) -> Result<TokioIo<Upgraded>, UpstreamError> {
    let stream = tokio::time::timeout(UPSTREAM_TIMEOUT, TcpStream::connect(&upstream.authority))
        .await
        .map_err(|_| UpstreamError::Timeout)?
        .map_err(UpstreamError::Connect)?;
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(stream))
            .await
            .map_err(|err| UpstreamError::Handshake(err.to_string()))?;
    // CONNECT hands the socket over only when the client connection is
    // driven in upgrade mode.
    let connection = connection.with_upgrades();
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::debug!(%err, "upstream proxy connection ended");
        }
    });

    let authority = authority_form(host, port);
    let mut builder = Request::builder()
        .method(Method::CONNECT)
        .uri(authority.clone())
        .header(HOST, authority);
    if let Some(authorization) = &upstream.authorization {
        builder = builder.header("proxy-authorization", authorization);
    }
    let request = builder
        .body(Empty::<Bytes>::new())
        .map_err(|err| UpstreamError::Request(err.to_string()))?;
    let response = tokio::time::timeout(UPSTREAM_TIMEOUT, sender.send_request(request))
        .await
        .map_err(|_| UpstreamError::Timeout)?
        .map_err(|err| UpstreamError::Request(err.to_string()))?;
    if !response.status().is_success() {
        return Err(UpstreamError::Rejected(response.status()));
    }
    let upgraded = hyper::upgrade::on(response)
        .await
        .map_err(|err| UpstreamError::Upgrade(err.to_string()))?;
    Ok(TokioIo::new(upgraded))
}

/// Forward one absolute-form plain-HTTP request through `upstream`.
///
/// The request keeps its absolute URI, which is what an HTTP proxy expects.
/// The upstream resolves the name, so no address pin applies on this path,
/// the same residual gap as CONNECT chaining. The response streams back.
///
/// # Errors
///
/// See [`UpstreamError`]; the caller reports them as 502.
pub async fn forward(
    upstream: &UpstreamProxy,
    request: Request<Incoming>,
) -> Result<Response<Incoming>, UpstreamError> {
    let stream = tokio::time::timeout(UPSTREAM_TIMEOUT, TcpStream::connect(&upstream.authority))
        .await
        .map_err(|_| UpstreamError::Timeout)?
        .map_err(UpstreamError::Connect)?;
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake::<_, Incoming>(TokioIo::new(stream))
            .await
            .map_err(|err| UpstreamError::Handshake(err.to_string()))?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::debug!(%err, "upstream proxy connection ended");
        }
    });

    let (mut parts, body) = request.into_parts();
    prepare_headers(&mut parts.headers);
    if let Some(authorization) = &upstream.authorization {
        let value = HeaderValue::from_str(authorization)
            .map_err(|err| UpstreamError::Request(err.to_string()))?;
        parts.headers.insert(PROXY_AUTHORIZATION, value);
    }
    tokio::time::timeout(
        UPSTREAM_TIMEOUT,
        sender.send_request(Request::from_parts(parts, body)),
    )
    .await
    .map_err(|_| UpstreamError::Timeout)?
    .map_err(|err| UpstreamError::Request(err.to_string()))
}

/// Authority-form target, bracketing an IPv6 host (`[::1]:443`).
fn authority_form(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::authority_form;

    #[test]
    fn authority_form_brackets_ipv6() {
        assert_eq!(authority_form("example.com", 443), "example.com:443");
        assert_eq!(authority_form("::1", 8443), "[::1]:8443");
        assert_eq!(authority_form("[::1]", 8443), "[::1]:8443");
        assert_eq!(authority_form("93.184.216.34", 80), "93.184.216.34:80");
    }
}
