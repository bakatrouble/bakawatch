//! Accept loop and per-connection HTTP/1 handling.
//!
//! hyper parses the request head (`serve_connection(...).with_upgrades()`);
//! this module owns the dispatch and the CONNECT policy: guard the target,
//! pick the upstream or the pinned direct address, then hand the upgraded
//! client socket to a byte relay. Plain-HTTP absolute-form requests go to
//! [`super::forward`].

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{Method, StatusCode};
use http_body_util::{BodyExt, Full, combinators::BoxBody};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};

use crate::config::EgressConfig;
use crate::guard::{DnsLookup, UrlSafetyError};
use crate::target::guard_target;

use super::CONNECT_TIMEOUT;
use super::upstream;

/// Response body type of the proxy: a refusal is one buffer, a forwarded
/// response streams from the origin.
pub type ProxyBody = BoxBody<Bytes, hyper::Error>;

/// A body that is one in-memory buffer.
pub fn full(bytes: Bytes) -> ProxyBody {
    Full::new(bytes).map_err(|never| match never {}).boxed()
}

/// Shared policy for one listener: validated settings plus the DNS seam.
pub struct Policy {
    /// Settings (upstreams, direct list, allowlist).
    pub config: EgressConfig,
    /// Resolver the guard uses; the proxy never resolves on its own.
    pub dns: Arc<dyn DnsLookup + Send + Sync>,
}

/// Accept connections until the task is aborted (the [`super::Proxy`] handle
/// owns the task and aborts it on drop).
pub async fn accept_loop(listener: TcpListener, policy: Arc<Policy>) {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                let policy = Arc::clone(&policy);
                tokio::spawn(async move {
                    if let Err(err) = serve(stream, policy).await {
                        tracing::debug!(%peer, %err, "egress connection ended");
                    }
                });
            }
            Err(err) => {
                tracing::warn!(%err, "egress accept failed");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// Serve one client connection; the CONNECT request upgrades it.
async fn serve(stream: TcpStream, policy: Arc<Policy>) -> Result<(), hyper::Error> {
    let _ = stream.set_nodelay(true);
    let service = service_fn(move |request| handle(request, Arc::clone(&policy)));
    hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await
}

/// One request on the client connection: CONNECT, or a plain-HTTP forward.
async fn handle(
    request: Request<Incoming>,
    policy: Arc<Policy>,
) -> Result<Response<ProxyBody>, Infallible> {
    if request.method() != Method::CONNECT {
        return Ok(super::forward::handle(request, policy.as_ref()).await);
    }
    let Some(authority) = request.uri().authority() else {
        return Ok(refuse(
            StatusCode::BAD_REQUEST,
            "CONNECT requires an authority-form target",
        ));
    };
    let Some(port) = authority.port_u16() else {
        return Ok(refuse(
            StatusCode::BAD_REQUEST,
            "CONNECT target must include a port",
        ));
    };
    let host = authority.host().to_owned();

    let target = match guard_target(&host, policy.dns.as_ref(), &policy.config.allow) {
        Ok(target) => target,
        Err(err) => return Ok(refusal_for(&err)),
    };

    let direct = policy.config.no_proxy.matches(&target.host);
    if !direct && let Some(upstream) = policy.config.upstream_for(port) {
        tracing::debug!(host = %target.host, port, upstream = %upstream.authority, "egress CONNECT");
        return match upstream::tunnel(upstream, &target.host, port).await {
            Ok(tunnel) => {
                spawn_relay(request, tunnel);
                Ok(established())
            }
            Err(err) => Ok(refuse(
                StatusCode::BAD_GATEWAY,
                &format!("upstream proxy failed: {err}"),
            )),
        };
    }

    tracing::debug!(host = %target.host, port, "egress CONNECT direct");
    match connect_pinned(&target.addresses, port).await {
        Ok(stream) => {
            spawn_relay(request, stream);
            Ok(established())
        }
        Err(err) => Ok(refuse(
            StatusCode::BAD_GATEWAY,
            &format!("connect failed: {err}"),
        )),
    }
}

/// Dial the checked addresses in resolver order, never re-resolving.
pub async fn connect_pinned(addresses: &[IpAddr], port: u16) -> std::io::Result<TcpStream> {
    let mut last = None;
    for address in addresses {
        let target = SocketAddr::new(*address, port);
        match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(err)) => {
                tracing::debug!(%target, %err, "egress connect attempt failed");
                last = Some(err);
            }
            Err(_) => {
                tracing::debug!(%target, "egress connect attempt timed out");
                last = Some(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "connect timed out",
                ));
            }
        }
    }
    Err(last.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "no address to connect to")
    }))
}

/// Answer 200, then relay the upgraded client socket to `target`.
fn spawn_relay<T>(request: Request<Incoming>, target: T)
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        match hyper::upgrade::on(request).await {
            Ok(upgraded) => relay(TokioIo::new(upgraded), target).await,
            Err(err) => tracing::debug!(%err, "egress upgrade failed"),
        }
    });
}

/// Copy bytes in both directions until either side closes.
async fn relay<C, T>(mut client: C, mut target: T)
where
    C: AsyncRead + AsyncWrite + Unpin,
    T: AsyncRead + AsyncWrite + Unpin,
{
    match tokio::io::copy_bidirectional(&mut client, &mut target).await {
        Ok((from_client, from_target)) => {
            tracing::debug!(from_client, from_target, "egress tunnel closed");
        }
        Err(err) => tracing::debug!(%err, "egress tunnel copy failed"),
    }
}

/// The tunnel is open: empty 200, no body.
fn established() -> Response<ProxyBody> {
    Response::builder()
        .status(StatusCode::OK)
        .body(full(Bytes::new()))
        .unwrap_or_else(|_| Response::new(full(Bytes::new())))
}

/// A refusal for a guard error: blocked names/addresses are 403, a failed
/// lookup or literal parse is 400/502.
#[must_use]
pub fn refusal_for(err: &UrlSafetyError) -> Response<ProxyBody> {
    match err {
        UrlSafetyError::BlockedHostname(_) | UrlSafetyError::BlockedIp(_) => {
            refuse(StatusCode::FORBIDDEN, &err.to_string())
        }
        UrlSafetyError::DnsLookupFailed(_) => refuse(StatusCode::BAD_GATEWAY, &err.to_string()),
        UrlSafetyError::InvalidUrl | UrlSafetyError::UnsupportedScheme => {
            refuse(StatusCode::BAD_REQUEST, &err.to_string())
        }
    }
}

/// Plain-text refusal, connection closed afterwards.
pub fn refuse(status: StatusCode, message: &str) -> Response<ProxyBody> {
    Response::builder()
        .status(status)
        .header(http::header::CONNECTION, "close")
        .body(full(Bytes::from(format!("{message}\n"))))
        .unwrap_or_else(|_| Response::new(full(Bytes::new())))
}
