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
use crate::routes::rest::http_problem::problem_response;
use crate::routes::rest::schema::media_check::{
    CheckFailure, CheckSuccess, MEDIA_CHECK_URL_MAX_BYTES,
};
use bakasync_config::ServeConfig;
use bakasync_media::proxy::SystemDns;
use bakasync_media::resolve::cors_probe::{CorsProbe, ProbeTransport, ReqwestTransport};
use bakasync_media::resolve::{
    Extractor, PlaybackMode, ResolveFailure, ResolveInput, resolve_media_source,
};
use bakasync_media::url_safety::AllowList;
use bakasync_media::url_safety::dns::DnsLookup;
use bakasync_media::ytdlp::YtDlp;
use bakasync_ratelimit::metrics::{
    MEDIA_CHECK, RateLimitMetrics, RejectionCounter, count_rejections,
};

/// Trimmed input with a bare host upgraded to `https://`.
/// Returns `None` for empty input.
fn normalize_check_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        return Some(trimmed.to_owned());
    }
    Some(format!("https://{trimmed}"))
}

/// Native iframe providers: the
/// `native` response field is true only for these hosts, not for direct
/// media files. The resolver keeps its own copy; this one must stay in sync.
fn is_native_provider(raw_url: &str) -> bool {
    const NATIVE_HOSTS: &[&str] = &[
        "youtube.com",
        "youtu.be",
        "youtube-nocookie.com",
        "vimeo.com",
    ];
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    NATIVE_HOSTS
        .iter()
        .any(|h| host == **h || host.ends_with(&format!(".{h}")))
}

/// `ResolveFailureReason` code for a resolver failure. SSRF denials
/// map to `source_unreachable`.
fn failure_code(failure: &ResolveFailure) -> &'static str {
    match failure {
        ResolveFailure::SsrfBlocked(_) | ResolveFailure::SourceUnreachable(_) => {
            "source_unreachable"
        }
        ResolveFailure::UnsupportedFormat => "unsupported_format",
        ResolveFailure::MetadataFailed(_) => "metadata_failed",
    }
}

/// User-facing message for a resolver failure.
fn failure_message(failure: &ResolveFailure) -> String {
    match failure {
        ResolveFailure::SsrfBlocked(_) => {
            "This URL cannot be fetched for security reasons.".to_owned()
        }
        ResolveFailure::UnsupportedFormat => "Progressive MPEG-TS / m2ts streams are not browser-playable. Use an HLS URL (main.m3u8 or master.m3u8) or an mp4 file instead.".to_owned(),
        ResolveFailure::MetadataFailed(message) | ResolveFailure::SourceUnreachable(message) => {
            message.clone()
        }
    }
}

/// User-facing message for a playable URL.
fn success_message(playback_mode: PlaybackMode, native: bool, is_live: bool) -> &'static str {
    if native {
        "Supported natively — ready to sync in a room."
    } else if playback_mode == PlaybackMode::Relay {
        "Playable via proxy — CORS is handled so rooms can sync it."
    } else if is_live {
        "Live stream detected — playable and syncable."
    } else {
        "Playable — ready to sync in a room."
    }
}

/// Resolver dependencies, held by value in axum [`State`] (mirrors the proxy
/// route). The CORS probe cache must stay shared across requests, so the
/// prober lives behind an [`Arc`]; cloning the deps for one request shares
/// the cache instead of resetting it. The check path never mints proxy
/// tokens (no `mintRelay` flag exists downstream; the resolver returns relay
/// URLs unminted and T20 mints them at join time).
pub struct MediaCheckDeps<E: Extractor, T: ProbeTransport, D: DnsLookup> {
    /// yt-dlp extractor (T16) or a test fake. Untouched on native fast paths.
    pub extractor: E,
    /// Shared CORS prober over `upstream_buffered_client()` or a test fake.
    pub cors: Arc<CorsProbe<T>>,
    /// DNS for the SSRF re-resolve check or a test fake.
    pub dns: D,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemptions.
    pub allow: AllowList,
}

/// Manual `Clone`: the shared prober is re-shared, never rebuilt, so `T`
/// needs no `Clone` (production `ReqwestTransport` has none).
impl<E, T, D> Clone for MediaCheckDeps<E, T, D>
where
    E: Extractor + Clone,
    T: ProbeTransport,
    D: DnsLookup + Clone,
{
    fn clone(&self) -> Self {
        Self {
            extractor: self.extractor.clone(),
            cors: Arc::clone(&self.cors),
            dns: self.dns.clone(),
            allow: self.allow.clone(),
        }
    }
}

/// A check answer: `200` with the verdict, or a `400` problem for a body
/// that is not a usable URL.
type CheckResponse = Response;

/// Typed `POST /api/media/check` body: one usable URL in.
#[derive(serde::Deserialize)]
struct MediaCheckBody {
    url: Option<String>,
}

/// Probe a media URL for playability.
/// `{url}` in, verdict shape out. Malformed bodies are 400 with
/// `invalid_url`/`invalid_json` problems; resolver failures are 200 with
/// `playable: false` (SSRF denials included: a failure, not a 500).
/// @route POST /api/media/check
/// @tag Media
/// @scope http
/// @security none
/// @body { type: object, properties: { url: { type: string, description: 'URL (or bare host, upgraded to https://) to check for playability.' } }, required: [url] } "URL to check for playability"
/// @return 200: { oneOf: [{ $ref: '#/components/schemas/CheckSuccess' }, { $ref: '#/components/schemas/CheckFailure' }] } "Playability verdict: CheckSuccess, or CheckFailure with playable false"
/// @return 400: $ProblemBody application/problem+json "Missing or malformed URL"
/// @return 429: $ProblemBody application/problem+json "Over the 10/min per-IP limit"
async fn check_handler<E, T, D>(
    State(deps): State<MediaCheckDeps<E, T, D>>,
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
    // The url is read through the typed body: a missing or non-string url
    // is `invalid_url`, as with the other typed-body reads.
    let body: MediaCheckBody = match serde_json::from_value(value) {
        Ok(body) => body,
        Err(_) => {
            return invalid();
        }
    };
    let Some(raw) = body.url.as_deref() else {
        return invalid();
    };
    if raw.len() > MEDIA_CHECK_URL_MAX_BYTES {
        return invalid();
    }
    let Some(normalized) = normalize_check_url(raw) else {
        return invalid();
    };
    let parsed = match url::Url::parse(&normalized) {
        Ok(parsed) if parsed.scheme() == "http" || parsed.scheme() == "https" => parsed,
        _ => return invalid(),
    };
    // The resolver re-parses and SSRF-gates `url`; this pre-check only keeps
    // the 400 for inputs that are not URLs at all.
    let url = parsed.to_string();
    let echo_url = url.clone();
    let MediaCheckDeps {
        extractor,
        cors,
        dns,
        allow,
    } = deps;
    let resolved = resolve_media_source(ResolveInput {
        url: &url,
        name: None,
        allow: &allow,
        dns: &dns,
        extractor: &extractor,
        cors: &cors,
    })
    .await;
    match resolved {
        Ok(media) => {
            let native = is_native_provider(&echo_url);
            let body = CheckSuccess {
                playable: true,
                url: echo_url,
                title: media.title.clone(),
                playback_mode: media.playback_mode,
                duration_seconds: media.duration_secs,
                is_live: media.is_live,
                native,
                stream_count: media.streams.len(),
                message: success_message(media.playback_mode, native, media.is_live),
            };
            (StatusCode::OK, Json(body)).into_response()
        }
        Err(failure) => {
            let body = CheckFailure {
                playable: false,
                url: echo_url.clone(),
                title: echo_url,
                failure_reason: failure_code(&failure),
                message: failure_message(&failure),
            };
            (StatusCode::OK, Json(body)).into_response()
        }
    }
}

/// Build the rate-limited check route over the given dependencies, counting
/// 429s into a fresh (unshared) counter. Tests that assert on the counter
/// use [`router_with_metrics`]; production uses [`production_router`].
pub fn router<E, T, D>(deps: MediaCheckDeps<E, T, D>) -> Router
where
    E: Extractor + Clone + Send + Sync + 'static,
    T: ProbeTransport + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
{
    router_with_metrics(deps, RateLimitMetrics::new())
}

/// Build the rate-limited check route over the given dependencies, counting
/// 429s into `metrics` (the same handle `/api/health` snapshots). The
/// counter middleware is outer to the governor layer, so denials pass
/// through it.
pub fn router_with_metrics<E, T, D>(
    deps: MediaCheckDeps<E, T, D>,
    metrics: RateLimitMetrics,
) -> Router
where
    E: Extractor + Clone + Send + Sync + 'static,
    T: ProbeTransport + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/media/check", post(check_handler::<E, T, D>))
        .layer(media_check_limit())
        .layer(axum::middleware::from_fn_with_state(
            RejectionCounter::new(metrics, MEDIA_CHECK),
            count_rejections,
        ))
        .with_state(deps)
}

/// Production dependencies: real yt-dlp, CORS probe over
/// `upstream_buffered_client()`, system DNS. Fails startup on a malformed
/// allowlist (fail closed, loud).
pub type ProductionDeps = MediaCheckDeps<YtDlp, ReqwestTransport, SystemDns>;

/// Production route: [`router`] over [`ProductionDeps`].
pub fn production_router(config: &ServeConfig, ytdlp: YtDlp) -> Result<Router, String> {
    production_router_with_metrics(config, ytdlp, RateLimitMetrics::new())
}

/// Production route counting 429s into `metrics` (the handle `/api/health`
/// snapshots). Fails startup on a malformed allowlist (fail closed, loud).
pub fn production_router_with_metrics(
    config: &ServeConfig,
    ytdlp: YtDlp,
    metrics: RateLimitMetrics,
) -> Result<Router, String> {
    let allow = AllowList::from_entries(&config.proxy_allow_private_hosts)
        .map_err(|e| format!("invalid PROXY_ALLOW_PRIVATE_HOSTS: {e}"))?;
    Ok(router_with_metrics(
        ProductionDeps {
            extractor: ytdlp,
            cors: Arc::new(CorsProbe::new(
                ReqwestTransport::with_upstream()
                    .map_err(|e| format!("media egress client failed: {e}"))?,
            )),
            dns: SystemDns,
            allow,
        },
        metrics,
    ))
}

#[cfg(test)]
mod tests;
