//! Rate-limit rejection counters feeding `/api/health`.
//!
//! `tower-governor` exposes no counters, so each limited route carries an
//! axum middleware ([`count_rejections`]) placed **outer** to its governor
//! layer. The middleware increments one [`AtomicU64`] per limit name on
//! each 429. `HealthState` (in `bakawatch-api`) snapshots the
//! counters under `rateLimit: {limits: {name: {rejected: n}}}`.
//!
//! The proxy route stacks two governors (per-IP outer, per-token inner), so
//! one rejection would pass two counters. [`count_rejections`] stamps a
//! counted 429 with a response-extension marker; an outer counter skips
//! marked responses, attributing the rejection to the innermost limit.

use bakawatch_schema::http::LimitRejections;
use bakawatch_schema::http::RateLimitLimits;
use bakawatch_schema::http::RateLimitSnapshot;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;

/// Per-IP proxy limit (`GET/HEAD /api/media/proxy/[token]`, 2400/min).
pub const PROXY_IP: &str = "proxy_ip";
/// Per-token proxy limit (1200/min).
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
    pub fn snapshot(&self) -> RateLimitSnapshot {
        RateLimitSnapshot {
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
        }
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
