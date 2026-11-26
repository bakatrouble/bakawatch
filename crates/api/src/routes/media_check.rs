//! `POST /api/media/check` playability probe (T22).
//!
//! Normalizes a bare host to `https://`, then runs the URL resolver
//! with relay minting disabled: the check path never mints proxy tokens
//! (relay URLs stay as source URLs; T20 mints them at join time). SSRF
//! rejections surface as `playable: false`, never as a 500.
//!
//! Response shape:
//! success `{playable, url, title, playbackMode, durationSeconds, isLive,
//! native, streamCount, message}`, failure `{playable: false, url, title,
//! failureReason, message}`. The `10/min per IP` limit is installed by
//! [`router`]; the layer answers 429 itself.

use bakawatch_schema::http::MediaCheckBody;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::Value;

use crate::ratelimit_layers::media_check_limit;
use crate::routes::http_problem::problem_response;
use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_media::config::MediaArgs;
use bakawatch_media::resolve::Extractor;
use bakawatch_media::resolve::check::{CheckDeps, CheckReport, InvalidUrl, check};
use bakawatch_media::resolve::cors_probe::{CorsProbe, ProbeTransport, ReqwestTransport};
use bakawatch_media::ytdlp::YtDlp;
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_ratelimit::metrics::{
    MEDIA_CHECK, RateLimitMetrics, RejectionCounter, count_rejections,
};
use bakawatch_schema::http::media::MEDIA_CHECK_URL_MAX_BYTES;
use bakawatch_schema::http::{CheckFailure, CheckSuccess};

/// Trimmed input with a bare host upgraded to `https://`.
/// Returns `None` for empty input.
/// The `Response` every check path returns.
type CheckResponse = Response;

/// Probe a media URL for playability.
/// `{url}` in, verdict shape out. Malformed bodies are 400 with
/// `invalid_url`/`invalid_json` problems; resolver failures are 200 with
/// `playable: false` (SSRF denials included: a failure, not a 500).
/// The route is mounted only when yt-dlp was available at startup; without
/// it the path is not mounted and the `/api` fallback answers 404.
/// @route POST /api/media/check
/// @tag Media
/// @scope http
/// @security none
/// @body { type: object, properties: { url: { type: string, description: 'URL (or bare host, upgraded to https://) to check for playability.' } }, required: [url] } "URL to check for playability"
/// @return 200: { oneOf: [{ $ref: '#/components/schemas/CheckSuccess' }, { $ref: '#/components/schemas/CheckFailure' }] } "Playability verdict: CheckSuccess, or CheckFailure with playable false"
/// @return 400: $ProblemBody application/problem+json "Missing or malformed URL"
/// @return 404: $ProblemBody application/problem+json "yt-dlp is not configured, so the route is not mounted"
/// @return 429: $ProblemBody application/problem+json "Over the 10/min per-IP limit"
async fn check_handler<E, T, D>(
    State(deps): State<CheckDeps<E, T, D>>,
    body: String,
) -> CheckResponse
where
    E: Extractor + Clone + Send + Sync + 'static,
    T: ProbeTransport + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
{
    let invalid: fn() -> CheckResponse = || {
        problem_response(
            StatusCode::BAD_REQUEST,
            "invalid_url",
            Some("Paste a valid http(s) URL."),
        )
    };
    let value: Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(_) => {
            return problem_response(
                StatusCode::BAD_REQUEST,
                "invalid_json",
                Some("Invalid JSON body"),
            );
        }
    };
    let body: MediaCheckBody = match serde_json::from_value(value) {
        Ok(body) => body,
        Err(_) => return invalid(),
    };
    let Some(raw) = body.url.as_deref() else {
        return invalid();
    };
    match check(&deps, raw, MEDIA_CHECK_URL_MAX_BYTES).await {
        Err(InvalidUrl) => invalid(),
        Ok(CheckReport::Playable(playable)) => (
            StatusCode::OK,
            Json(CheckSuccess {
                playable: true,
                url: playable.url,
                title: playable.title,
                playback_mode: playable.playback_mode,
                duration_seconds: playable.duration_seconds,
                is_live: playable.is_live,
                native: playable.native,
                stream_count: playable.stream_count,
                message: playable.message,
            }),
        )
            .into_response(),
        Ok(CheckReport::Unplayable(unplayable)) => (
            StatusCode::OK,
            Json(CheckFailure {
                playable: false,
                url: unplayable.url.clone(),
                title: unplayable.url,
                failure_reason: unplayable.failure_reason,
                message: unplayable.message,
            }),
        )
            .into_response(),
    }
}

/// Build the rate-limited check route over the given dependencies, counting
/// 429s into a fresh (unshared) counter. Tests that assert on the counter
/// use [`router_with_metrics`]; production uses [`production_router`].
pub fn router<E, T, D>(deps: CheckDeps<E, T, D>) -> Router
where
    E: Extractor + Clone + Send + Sync + 'static,
    T: ProbeTransport + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
{
    router_with_metrics(deps, RateLimitMetrics::new(), ClientIpExtractor::new())
}

/// Build the rate-limited check route over the given dependencies, counting
/// 429s into `metrics` (the same handle `/api/health` snapshots) and keying
/// the per-IP limit on `client_ip`. The counter middleware is outer to the
/// governor layer, so denials pass through it.
pub fn router_with_metrics<E, T, D>(
    deps: CheckDeps<E, T, D>,
    metrics: RateLimitMetrics,
    client_ip: ClientIpExtractor,
) -> Router
where
    E: Extractor + Clone + Send + Sync + 'static,
    T: ProbeTransport + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/media/check", post(check_handler::<E, T, D>))
        .layer(media_check_limit(client_ip))
        .layer(axum::middleware::from_fn_with_state(
            RejectionCounter::new(metrics, MEDIA_CHECK),
            count_rejections,
        ))
        .with_state(deps)
}

/// Production dependencies: real yt-dlp, CORS probe over
/// `upstream_buffered_client()`, system DNS. Fails startup on a malformed
/// allowlist (fail closed, loud).
pub type ProductionDeps = CheckDeps<YtDlp, ReqwestTransport, SystemDns>;

/// Production route: [`router`] over [`ProductionDeps`].
pub fn production_router(media: &MediaArgs, ytdlp: YtDlp) -> Result<Router, String> {
    production_router_with_metrics(
        media,
        ytdlp,
        RateLimitMetrics::new(),
        ClientIpExtractor::new(),
    )
}

/// Production route counting 429s into `metrics` (the handle `/api/health`
/// snapshots). Fails startup on a malformed allowlist (fail closed, loud).
pub fn production_router_with_metrics(
    media: &MediaArgs,
    ytdlp: YtDlp,
    metrics: RateLimitMetrics,
    client_ip: ClientIpExtractor,
) -> Result<Router, String> {
    let allow = AllowList::from_entries(&media.proxy_allow_private_hosts_normalized())
        .map_err(|e| format!("invalid PROXY_ALLOW_PRIVATE_HOSTS: {e}"))?;
    let jellyfin = media
        .jellyfin_servers()
        .map_err(|e| format!("invalid media.jellyfin: {e}"))?;
    Ok(router_with_metrics(
        ProductionDeps {
            extractor: ytdlp,
            cors: Arc::new(CorsProbe::new(
                ReqwestTransport::with_upstream()
                    .map_err(|e| format!("media egress client failed: {e}"))?,
            )),
            dns: SystemDns,
            allow,
            jellyfin,
        },
        metrics,
        client_ip,
    ))
}
