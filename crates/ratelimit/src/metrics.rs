//! Rate-limit rejection counters feeding `/api/health`.
//!
//! `tower-governor` exposes no counters, so each limited route carries an
//! axum middleware ([`count_rejections`]) placed **outer** to its governor
//! layer. The middleware increments one [`AtomicU64`] per limit name on
//! each 429. `HealthState` (in `bakasync-api`) snapshots the
//! counters under `rateLimit: {limits: {name: {rejected: n}}}`.
//!
//! The proxy route stacks two governors (per-IP outer, per-token inner), so
//! one rejection would pass two counters. [`count_rejections`] stamps a
//! counted 429 with a response-extension marker; an outer counter skips
//! marked responses, attributing the rejection to the innermost limit.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

/// Per-IP proxy limit (`GET/HEAD /api/media/proxy/[token]`, 240/min).
pub const PROXY_IP: &str = "proxy_ip";
/// Per-token proxy limit (120/min).
pub const PROXY_TOKEN: &str = "proxy_token";
/// `POST /api/media/check` limit (10/min per IP).
pub const MEDIA_CHECK: &str = "media_check";
/// Playlist-preview limit (30/min per user; no route wires it yet).
pub const PLAYLIST_PREVIEW: &str = "playlist_preview";

/// One counter per limit name, shared by the counting middleware and the
/// health snapshot. Clone shares the counters.
#[derive(Debug, Default)]
struct Counters {
    proxy_ip: AtomicU64,
    proxy_token: AtomicU64,
    media_check: AtomicU64,
    playlist_preview: AtomicU64,
}

/// Shared rejection counters. Clone shares the underlying [`AtomicU64`]s.
#[derive(Debug, Clone, Default)]
pub struct RateLimitMetrics {
    counters: Arc<Counters>,
}

/// Rejection count for one limit name: `{rejected: n}`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LimitRejections {
    /// 429s counted for the limit.
    pub rejected: u64,
}

/// Per-limit rejection counts under `rateLimit.limits`, keyed by limit
/// name. All four names are always present so the shape is stable.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RateLimitLimits {
    /// `GET/HEAD /api/media/proxy/[token]` per-IP rejections.
    pub proxy_ip: LimitRejections,
    /// `GET/HEAD /api/media/proxy/[token]` per-token rejections.
    pub proxy_token: LimitRejections,
    /// `POST /api/media/check` rejections.
    pub media_check: LimitRejections,
    /// Playlist-preview rejections (no route wires it yet).
    pub playlist_preview: LimitRejections,
}

/// `rateLimit` body fragment: `{limits: {name: {rejected: n}}}`. All four
/// names are always present so the shape is stable.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RateLimitSnapshot {
    /// Per-limit rejection counts.
    pub limits: RateLimitLimits,
}

impl RateLimitMetrics {
    /// Fresh zeroed counters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Increment the named limit's rejection counter. Unknown names are
    /// ignored (a typo must not panic a request path).
    pub fn record_rejected(&self, name: &str) {
        let counter = match name {
            PROXY_IP => &self.counters.proxy_ip,
            PROXY_TOKEN => &self.counters.proxy_token,
            MEDIA_CHECK => &self.counters.media_check,
            PLAYLIST_PREVIEW => &self.counters.playlist_preview,
            _ => return,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    /// Rejections recorded for `name` (0 for unknown names).
    #[must_use]
    pub fn rejected(&self, name: &str) -> u64 {
        let load = |v: &AtomicU64| v.load(Ordering::Relaxed);
        match name {
            PROXY_IP => load(&self.counters.proxy_ip),
            PROXY_TOKEN => load(&self.counters.proxy_token),
            MEDIA_CHECK => load(&self.counters.media_check),
            PLAYLIST_PREVIEW => load(&self.counters.playlist_preview),
            _ => 0,
        }
    }

    /// `rateLimit` body fragment: `{limits: {name: {rejected: n}}}`. All
    /// four names are always present so the shape is stable.
    #[must_use]
    pub fn snapshot(&self) -> Value {
        let snapshot = RateLimitSnapshot {
            limits: RateLimitLimits {
                proxy_ip: LimitRejections {
                    rejected: self.rejected(PROXY_IP),
                },
                proxy_token: LimitRejections {
                    rejected: self.rejected(PROXY_TOKEN),
                },
                media_check: LimitRejections {
                    rejected: self.rejected(MEDIA_CHECK),
                },
                playlist_preview: LimitRejections {
                    rejected: self.rejected(PLAYLIST_PREVIEW),
                },
            },
        };
        // Plain counters serialize infallibly in practice (`u64` fields); the
        // null fallback keeps this infallible instead of panicking.
        serde_json::to_value(snapshot).unwrap_or(Value::Null)
    }
}

/// Marker stamped onto a counted 429 (response extension, never sent to
/// the client) so an outer counter for a stacked limit skips it.
#[derive(Clone, Copy)]
struct CountedRejection;

/// State for [`count_rejections`]: which counter, under which limit name.
#[derive(Debug, Clone)]
pub struct RejectionCounter {
    metrics: RateLimitMetrics,
    name: &'static str,
}

impl RejectionCounter {
    /// Count 429s into `metrics` under `name` (one of the `*_` constants).
    #[must_use]
    pub fn new(metrics: RateLimitMetrics, name: &'static str) -> Self {
        Self { metrics, name }
    }
}

/// Count a 429 from the inner governor layer. Install outer to the
/// governor layer (`.layer(governor).layer(from_fn_with_state(...))`) so
/// the denial passes through here. Skips responses already counted by an
/// inner limit on a stacked route.
pub async fn count_rejections(
    State(counter): State<RejectionCounter>,
    req: Request,
    next: Next,
) -> Response {
    let mut res = next.run(req).await;
    if res.status() == StatusCode::TOO_MANY_REQUESTS
        && res.extensions().get::<CountedRejection>().is_none()
    {
        counter.metrics.record_rejected(counter.name);
        res.extensions_mut().insert(CountedRejection);
    }
    res
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use http::Request as HttpRequest;
    use serde_json::json;
    use tower::ServiceExt as _;

    use super::*;
    use crate::http::{
        MEDIA_CHECK_BURST, MEDIA_CHECK_PER_MINUTE, keyed_limit, keyed_limit_nonzero,
    };
    use crate::keys::ClientIpExtractor;
    use crate::nonzero;

    fn ip_request(ip: IpAddr) -> HttpRequest<Body> {
        let mut req = HttpRequest::builder()
            .method("POST")
            .uri("/api/media/check")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(ip, 4433)));
        req
    }

    fn local_ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 168, 9, last))
    }

    fn counted_route(metrics: &RateLimitMetrics, name: &'static str) -> axum::Router {
        axum::Router::new()
            .route(
                "/api/media/check",
                axum::routing::post(|| async { "ok" }).get(|| async { "ok" }),
            )
            .layer(media_check_layer())
            .layer(axum::middleware::from_fn_with_state(
                RejectionCounter::new(metrics.clone(), name),
                count_rejections,
            ))
    }

    // By-value is dictated by `GovernorLayer::error_handler`, not a choice.
    #[allow(clippy::needless_pass_by_value)]
    fn test_denial(error: tower_governor::GovernorError) -> axum::response::Response {
        use axum::body::Body as AxumBody;
        let status = match error {
            tower_governor::GovernorError::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
            tower_governor::GovernorError::UnableToExtractKey => StatusCode::INTERNAL_SERVER_ERROR,
            tower_governor::GovernorError::Other { code, .. } => code,
        };
        let mut res = axum::response::Response::new(AxumBody::empty());
        *res.status_mut() = status;
        res
    }

    fn media_check_layer() -> crate::http::KeyedRateLimitLayer<ClientIpExtractor> {
        const PER_MINUTE: std::num::NonZeroU32 = nonzero(MEDIA_CHECK_PER_MINUTE);
        const BURST: std::num::NonZeroU32 = nonzero(MEDIA_CHECK_BURST);
        keyed_limit_nonzero(PER_MINUTE, BURST, ClientIpExtractor::new(), test_denial)
    }

    #[tokio::test]
    async fn counter_increments_on_a_429() {
        let metrics = RateLimitMetrics::new();
        let app = counted_route(&metrics, MEDIA_CHECK);
        for _ in 0..MEDIA_CHECK_BURST {
            let res = app.clone().oneshot(ip_request(local_ip(51))).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
        }
        assert_eq!(metrics.rejected(MEDIA_CHECK), 0);
        let res = app.oneshot(ip_request(local_ip(51))).await.unwrap();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(metrics.rejected(MEDIA_CHECK), 1);
        // Other limits are untouched.
        assert_eq!(metrics.rejected(PROXY_IP), 0);
    }

    #[tokio::test]
    async fn stacked_counters_attribute_to_the_innermost_limit() {
        let metrics = RateLimitMetrics::new();
        // Inner governor with a smaller burst rejects first; the outer
        // counter must skip the marked response (no double count).
        let inner = keyed_limit(10, 2, ClientIpExtractor::new(), test_denial)
            .expect("test constants are nonzero");
        let app = axum::Router::new()
            .route(
                "/api/media/check",
                axum::routing::post(|| async { "ok" }).get(|| async { "ok" }),
            )
            .layer(inner)
            .layer(axum::middleware::from_fn_with_state(
                RejectionCounter::new(metrics.clone(), PROXY_TOKEN),
                count_rejections,
            ))
            .layer(media_check_layer())
            .layer(axum::middleware::from_fn_with_state(
                RejectionCounter::new(metrics.clone(), PROXY_IP),
                count_rejections,
            ));
        for _ in 0..2 {
            let res = app.clone().oneshot(ip_request(local_ip(52))).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
        }
        let res = app.oneshot(ip_request(local_ip(52))).await.unwrap();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(metrics.rejected(PROXY_TOKEN), 1);
        assert_eq!(metrics.rejected(PROXY_IP), 0);
    }

    #[test]
    fn snapshot_shape_lists_all_limits() {
        let metrics = RateLimitMetrics::new();
        metrics.record_rejected(MEDIA_CHECK);
        metrics.record_rejected(MEDIA_CHECK);
        metrics.record_rejected("bogus-name");
        assert_eq!(
            metrics.snapshot(),
            json!({
                "limits": {
                    "proxy_ip": { "rejected": 0 },
                    "proxy_token": { "rejected": 0 },
                    "media_check": { "rejected": 2 },
                    "playlist_preview": { "rejected": 0 },
                },
            })
        );
    }
}
