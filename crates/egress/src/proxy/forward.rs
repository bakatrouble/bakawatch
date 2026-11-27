//! Plain-HTTP forwarding for absolute-form `GET` and `HEAD` requests.
//!
//! ffmpeg's `-http_proxy` sends `GET http://host:port/path HTTP/1.1` for
//! `http://` inputs. The target goes through the same guard as a CONNECT
//! target, the request is sent over one connection dialed to a checked
//! address (pinned, never re-resolved), and the origin's response streams
//! back. Every redirect ffmpeg follows is a new request and is guarded again.
//!
//! Direct: the forwarded request is origin-form with `Connection: close`, and
//! the proxy's own hop headers are removed. Chained: when an upstream proxy
//! is configured for the port (and the host is not in `MEDIA__NO_PROXY`), the
//! absolute-form request goes to the upstream unchanged, with its
//! `Proxy-Authorization`, as [`UpstreamProxy::forward`] does. The upstream
//! resolves the name, so the address pin does not apply on that path (the
//! same residual gap as CONNECT chaining).
//!
//! HTTPS never comes here: it uses CONNECT.

use http::uri::PathAndQuery;
use http::{Method, Request, Response, StatusCode, Uri, header};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;

use crate::config::UpstreamProxy;
use crate::guard::UrlSafetyError;
use crate::target::{GuardedTarget, guard_target};

use super::server::{Policy, ProxyBody, connect_pinned, refusal_for, refuse};

/// Hop-by-hop and proxy-only headers that must not reach the origin.
const STRIPPED_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authorization",
    "te",
    "trailer",
    "upgrade",
];

/// Answer one absolute-form request. Every failure is a refusal response.
pub async fn handle(request: Request<Incoming>, policy: &Policy) -> Response<ProxyBody> {
    if let Some(refusal) = rejection(&request) {
        return refusal;
    }
    let uri = request.uri().clone();
    let Some(authority) = uri.authority() else {
        return refuse(
            StatusCode::BAD_REQUEST,
            "absolute-form http:// URL required",
        );
    };
    let port = authority.port_u16().unwrap_or(80);
    let host = authority.host().to_owned();

    let target = match guard_target(&host, policy.dns.as_ref(), &policy.config.allow) {
        Ok(target) => target,
        Err(err) => return refusal_for(&err),
    };

    if let Some(upstream) = policy.chain_upstream(&target.host, port) {
        tracing::debug!(host = %target.host, port, upstream = %upstream.authority, "egress plain-HTTP chain");
        return upstream.forward_via_upstream(request).await;
    }

    forward_direct(request, &target, port, authority.as_str()).await
}

/// The refusal for a request this module cannot forward, if any.
fn rejection(request: &Request<Incoming>) -> Option<Response<ProxyBody>> {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return Some(refuse(
            StatusCode::METHOD_NOT_ALLOWED,
            "egress accepts CONNECT and absolute-form GET/HEAD only",
        ));
    }
    match request.uri().scheme_str() {
        Some("http") => None,
        Some("https") => Some(refuse(StatusCode::BAD_REQUEST, "https targets use CONNECT")),
        _ => Some(refuse(
            StatusCode::BAD_REQUEST,
            "absolute-form http:// URL required",
        )),
    }
}

/// Dial a checked address, send the origin-form request, stream the answer.
async fn forward_direct(
    request: Request<Incoming>,
    target: &GuardedTarget,
    port: u16,
    authority: &str,
) -> Response<ProxyBody> {
    let stream = match connect_pinned(&target.addresses, port).await {
        Ok(stream) => stream,
        Err(err) => return refuse(StatusCode::BAD_GATEWAY, &format!("connect failed: {err}")),
    };
    let (mut sender, connection) =
        match hyper::client::conn::http1::handshake(TokioIo::new(stream)).await {
            Ok(parts) => parts,
            Err(err) => {
                return refuse(
                    StatusCode::BAD_GATEWAY,
                    &format!("origin handshake failed: {err}"),
                );
            }
        };
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::debug!(%err, "egress origin connection ended");
        }
    });

    let outgoing = match origin_form(request, authority) {
        Ok(outgoing) => outgoing,
        Err(err) => return refusal_for(&err),
    };
    match sender.send_request(outgoing).await {
        Ok(response) => {
            tracing::debug!(host = %target.host, port, "egress plain-HTTP forward");
            response.map(BodyExt::boxed)
        }
        Err(err) => refuse(
            StatusCode::BAD_GATEWAY,
            &format!("origin request failed: {err}"),
        ),
    }
}

/// Rewrite an absolute-form request for the origin: origin-form target,
/// `Host` kept or filled in, hop headers removed, and `Connection: close`.
fn origin_form(
    request: Request<Incoming>,
    authority: &str,
) -> Result<Request<Incoming>, UrlSafetyError> {
    let (mut parts, body) = request.into_parts();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map_or("/", PathAndQuery::as_str)
        .to_owned();
    parts.uri = path_and_query
        .parse::<Uri>()
        .map_err(|_| UrlSafetyError::InvalidUrl)?;

    prepare_headers(&mut parts.headers);
    if !parts.headers.contains_key(header::HOST) {
        let host =
            header::HeaderValue::from_str(authority).map_err(|_| UrlSafetyError::InvalidUrl)?;
        parts.headers.insert(header::HOST, host);
    }

    Ok(Request::from_parts(parts, body))
}

/// Strip hop-by-hop and proxy-only headers and ask for a closed connection.
/// Shared by the direct forward and the upstream chain.
pub(super) fn prepare_headers(headers: &mut header::HeaderMap) {
    for name in STRIPPED_HEADERS {
        headers.remove(*name);
    }
    headers.insert(
        header::CONNECTION,
        header::HeaderValue::from_static("close"),
    );
}

impl UpstreamProxy {
    /// Forward the request unchanged through `upstream`.
    async fn forward_via_upstream(&self, request: Request<Incoming>) -> Response<ProxyBody> {
        match self.forward(request).await {
            Ok(response) => response.map(BodyExt::boxed),
            Err(err) => refuse(
                StatusCode::BAD_GATEWAY,
                &format!("upstream proxy failed: {err}"),
            ),
        }
    }
}

impl Policy {
    /// The upstream proxy to chain to, or `None` when the host bypasses it.
    pub(super) fn chain_upstream<'a>(&'a self, host: &str, port: u16) -> Option<&'a UpstreamProxy> {
        if self.config.no_proxy.matches(host) {
            return None;
        }
        self.config.upstream_for(port)
    }
}
