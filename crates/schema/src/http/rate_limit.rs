//! `rateLimit` body fragment: per-limit 429 rejection counters.

use serde::Serialize;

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
