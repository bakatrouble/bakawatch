//! API rate-limit layers: denial-to-response mapping plus the named constructors.
//!
//! The generic machinery (quotas, keyed layers, extractors, counters) lives
//! in `bakasync-ratelimit`; this module passes [`governor_problem`] as the
//! denial handler so denials render as problem responses.

use std::num::NonZeroU32;

use axum::response::Response;
use tower_governor::GovernorError;

use crate::routes::rest::http_problem::{
    problem_response, problem_response_with_headers, status_code,
};
use bakasync_ratelimit::http::{
    KeyedRateLimitLayer, MEDIA_CHECK_BURST, MEDIA_CHECK_PER_MINUTE, OTLP_IP_BURST,
    OTLP_IP_PER_MINUTE, PLAYLIST_PREVIEW_BURST, PLAYLIST_PREVIEW_PER_MINUTE, PROXY_IP_BURST,
    PROXY_IP_PER_MINUTE, PROXY_TOKEN_BURST, PROXY_TOKEN_PER_MINUTE, keyed_limit_nonzero,
};
use bakasync_ratelimit::keys::{ClientIpExtractor, ProxyTokenExtractor, SessionUserExtractor};
use bakasync_ratelimit::nonzero;

/// Problem response for a `tower-governor` denial. Keeps the limiter's
/// headers (`Retry-After` and friends) and the `retry-after` wait in the
/// detail. Codes: `too_many_requests` (429), `rate_limit_key_unavailable`
/// (500, no peer address), and the status-derived code for key errors (400).
#[must_use]
pub fn governor_problem(error: GovernorError) -> Response {
    match error {
        GovernorError::TooManyRequests { wait_time, headers } => problem_response_with_headers(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            &status_code(axum::http::StatusCode::TOO_MANY_REQUESTS),
            Some(&format!("Too Many Requests! Wait for {wait_time}s")),
            &headers.unwrap_or_default(),
        ),
        GovernorError::UnableToExtractKey => problem_response(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "rate_limit_key_unavailable",
            Some("Unable To Extract Key!"),
        ),
        GovernorError::Other { code, msg, headers } => problem_response_with_headers(
            code,
            &status_code(code),
            msg.as_deref(),
            &headers.unwrap_or_default(),
        ),
    }
}

/// Proxy per-IP limit: 2400/min (10x the 240/min baseline).
#[must_use]
pub fn proxy_ip_limit() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PROXY_IP_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PROXY_IP_BURST);
    keyed_limit_nonzero(
        PER_MINUTE,
        BURST,
        ClientIpExtractor::new(),
        governor_problem,
    )
}

/// Proxy per-token limit: 1200/min (10x).
#[must_use]
pub fn proxy_token_limit() -> KeyedRateLimitLayer<ProxyTokenExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PROXY_TOKEN_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PROXY_TOKEN_BURST);
    keyed_limit_nonzero(PER_MINUTE, BURST, ProxyTokenExtractor, governor_problem)
}

/// Media-check limit: 10/min per IP.
#[must_use]
pub fn media_check_limit() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(MEDIA_CHECK_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(MEDIA_CHECK_BURST);
    keyed_limit_nonzero(
        PER_MINUTE,
        BURST,
        ClientIpExtractor::new(),
        governor_problem,
    )
}

/// OTLP browser proxy limit: 120/min per IP (browsers flush every few
/// seconds per tab; same order as the media-proxy token limit).
#[must_use]
pub fn otlp_ip_limit() -> KeyedRateLimitLayer<ClientIpExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(OTLP_IP_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(OTLP_IP_BURST);
    keyed_limit_nonzero(
        PER_MINUTE,
        BURST,
        ClientIpExtractor::new(),
        governor_problem,
    )
}

/// Playlist-preview limit: 30/min per user (number chosen here).
#[must_use]
pub fn playlist_preview_limit(
    session_cookie_name: &str,
) -> KeyedRateLimitLayer<SessionUserExtractor> {
    const PER_MINUTE: NonZeroU32 = nonzero(PLAYLIST_PREVIEW_PER_MINUTE);
    const BURST: NonZeroU32 = nonzero(PLAYLIST_PREVIEW_BURST);
    keyed_limit_nonzero(
        PER_MINUTE,
        BURST,
        SessionUserExtractor::new(session_cookie_name),
        governor_problem,
    )
}
