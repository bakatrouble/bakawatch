//! `GET`/`HEAD /api/media/local/{id}` (L01, PLAN §2.2): capability-gated range
//! reads over cached 256 KiB blocks (`private, max-age=15`), with provider
//! fallback (504), 200/206/416, per-IP 2400/min + per-viewer 1200/min (10x) layers.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use serde::Deserialize;
use tower_governor::{GovernorError, key_extractor::KeyExtractor};

use crate::media::local::{
    ChunkError, LocalMediaMeta, LocalStore, MAX_SINGLE_READ_BYTES, ParsedRange, RangeError,
    ValidateOutcome, blocks_for_range, content_range_value, invalidate_room_viewers,
    local_media_read_event_for, parse_range_header, validate_viewer_capability,
};
use crate::media::local::{MAX_AGE_SECS, relay::PendingChunks, relay::ProviderTable};
use crate::ws::{Fanout, FanoutEvent, WsState};

/// Timeout for one provider block read (504 on expiry).
pub const PROVIDER_TIMEOUT: Duration = Duration::from_secs(10);

/// Sustained per-viewer rate and burst (mirrors the proxy per-token 1200/min).
pub const LOCAL_VIEWER_PER_MINUTE: u32 = 1200;
pub const LOCAL_VIEWER_BURST: u32 = 1200;

/// Shared range-route state over [`LocalStore`]; tests inject [`MemoryLocalStore`](crate::media::local::MemoryLocalStore).
#[derive(Clone, Debug)]
pub struct LocalRangeState<S> {
    /// Viewer caps, relay meta, block cache.
    pub store: S,
    pub fanout: Fanout,
    pub pending: PendingChunks,
    pub providers: ProviderTable,
    pub provider_timeout: Duration,
}

impl LocalRangeState<crate::storage::valkey::Store> {
    /// Production state from shared WS state. `None` without a store.
    #[must_use]
    pub fn live(ws: &WsState) -> Option<Self> {
        ws.store().map(|store| Self {
            store: store.clone(),
            fanout: ws.fanout().clone(),
            pending: ws.pending_chunks().clone(),
            providers: ws.providers().clone(),
            provider_timeout: PROVIDER_TIMEOUT,
        })
    }
}

/// `?vt=&uid=` query (both required; missing answers 403 like a bad token).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct LocalQuery {
    vt: Option<String>,
    uid: Option<String>,
}

/// Peer address for the range route: `None` fails closed with 500. Newtype
/// because axum 0.8's `Option<T>` extractor needs `OptionalFromRequestParts`.
pub struct MaybePeer(pub Option<IpAddr>);

impl<St> axum::extract::FromRequestParts<St> for MaybePeer
where
    St: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &St,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0.ip()),
        ))
    }
}

/// Keys the per-viewer limit on the `uid` query value (missing denies 400).
#[derive(Clone, Debug, Default)]
pub struct LocalViewerExtractor;

impl KeyExtractor for LocalViewerExtractor {
    type Key = String;

    fn extract<T>(&self, req: &http::Request<T>) -> Result<String, GovernorError> {
        req.uri()
            .query()
            .unwrap_or_default()
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(name, _)| *name == "uid")
            .map(|(_, value)| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| GovernorError::Other {
                code: StatusCode::BAD_REQUEST,
                msg: None,
                headers: None,
            })
    }
}

#[derive(Debug)]
enum FetchError {
    Timeout,
    Provider(String),
    Store(String),
}

async fn fetch_bytes<S: LocalStore>(
    state: &LocalRangeState<S>,
    meta: &LocalMediaMeta,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, FetchError> {
    let mut assembled = Vec::with_capacity((end - start + 1) as usize);
    for block_start in blocks_for_range(start, end) {
        let block = match state.store.block_get(&meta.id, block_start).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => read_block_from_provider(state, meta, block_start).await?,
            Err(e) => return Err(FetchError::Store(e.to_string())),
        };
        let from = start.saturating_sub(block_start) as usize;
        let to = (end - block_start + 1).min(block.len() as u64) as usize;
        if from >= block.len() || from >= to {
            return Err(FetchError::Timeout);
        }
        assembled.extend_from_slice(&block[from..to]);
    }
    Ok(assembled)
}

/// Read one aligned block from the provider: publish `local-media:read`,
/// wait for the matching chunk, cache the bytes on success.
async fn read_block_from_provider<S: LocalStore>(
    state: &LocalRangeState<S>,
    meta: &LocalMediaMeta,
    block_start: u64,
) -> Result<Vec<u8>, FetchError> {
    use crate::media::local::BLOCK_BYTES;

    let size = meta.size_bytes.ok_or(FetchError::Timeout)?;
    let end = (block_start + BLOCK_BYTES - 1).min(size - 1);
    let (request_id, rx) = state.pending.begin();
    state.fanout.publish(FanoutEvent::room(
        &meta.room_id,
        local_media_read_event_for(
            &meta.room_id,
            &meta.owner_user_id,
            &request_id,
            &meta.id,
            block_start,
            end,
        ),
    ));
    let result = tokio::time::timeout(state.provider_timeout, rx).await;
    state.pending.cancel(&request_id);
    match result {
        Err(_) => Err(FetchError::Timeout),
        Ok(Err(_)) => Err(FetchError::Timeout),
        Ok(Ok(Err(ChunkError::Timeout))) => Err(FetchError::Timeout),
        Ok(Ok(Err(ChunkError::Provider(message)))) => Err(FetchError::Provider(message)),
        Ok(Ok(Ok(bytes))) => {
            if bytes.is_empty() {
                return Err(FetchError::Timeout);
            }
            state
                .store
                .block_put(&meta.id, block_start, &bytes)
                .await
                .map_err(|e| FetchError::Store(e.to_string()))?;
            Ok(bytes)
        }
    }
}

/// JSON error for `GET`, bare status for `HEAD` (proxy parity).
fn error(status: StatusCode, message: &str, head_only: bool) -> Response {
    if head_only {
        return Response::builder()
            .status(status)
            .body(Body::empty())
            .expect("static error status builds");
    }
    let body = serde_json::json!({ "error": message }).to_string();
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Body::from(body))
        .expect("static error status builds")
}

/// Serve one range request (`client_ip` `None` fails closed with 500).
#[allow(clippy::too_many_arguments)]
pub async fn serve_local_range<S: LocalStore>(
    state: &LocalRangeState<S>,
    media_id: &str,
    vt: Option<&str>,
    uid: Option<&str>,
    client_ip: Option<IpAddr>,
    range: Option<&str>,
    head_only: bool,
) -> Response {
    let (Some(vt), Some(uid)) = (vt, uid) else {
        return error(StatusCode::FORBIDDEN, "invalid_capability", head_only);
    };
    let Some(ip) = client_ip else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "connect_info_missing",
            head_only,
        );
    };

    let meta = match state.store.meta_get(media_id).await {
        Ok(Some(meta)) => meta,
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", head_only),
        Err(_) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_unavailable",
                head_only,
            );
        }
    };
    let size = match meta.size_bytes {
        Some(size) if size > 0 => size,
        _ => return error(StatusCode::NOT_FOUND, "not_ready", head_only),
    };
    if !meta.ready {
        return error(StatusCode::NOT_FOUND, "not_ready", head_only);
    }

    match validate_viewer_capability(&state.store, &meta.room_id, uid, vt, &ip.to_string()).await {
        Ok(ValidateOutcome::Valid) => {}
        Ok(ValidateOutcome::Invalid) => {
            return error(StatusCode::FORBIDDEN, "invalid_capability", head_only);
        }
        Err(_) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_unavailable",
                head_only,
            );
        }
    }

    if !state.providers.is_online(&meta.room_id, &meta.id) {
        // Zero presence: capabilities die here, even before the 410.
        if let Err(err) = invalidate_room_viewers(&state.store, &meta.room_id).await {
            tracing::warn!(room = %crate::telemetry::redact("room", &meta.room_id), %err, "local range: viewer invalidation failed");
        }
        return error(StatusCode::GONE, "owner_offline", head_only);
    }

    let (status, start, mut end) = match parse_range_header(range, size) {
        Ok(ParsedRange::Full) => (StatusCode::OK, 0, size - 1),
        Ok(ParsedRange::Ranged { start, end }) => (StatusCode::PARTIAL_CONTENT, start, end),
        Err(RangeError::Unsatisfiable) => {
            let mut response = error(
                StatusCode::RANGE_NOT_SATISFIABLE,
                "range_not_satisfiable",
                head_only,
            );
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                format!("bytes */{size}")
                    .parse()
                    .expect("static range builds"),
            );
            return response;
        }
    };
    // One read serves at most MAX_SINGLE_READ_BYTES: a huge `Range` is clamped
    // to `start..start + MAX` and answered 206 with the capped `Content-Range`,
    // so the `Vec::with_capacity` in `fetch_bytes` never grows with the ask.
    if status == StatusCode::PARTIAL_CONTENT && end - start + 1 > MAX_SINGLE_READ_BYTES {
        end = start + MAX_SINGLE_READ_BYTES - 1;
    }

    let bytes = match fetch_bytes(state, &meta, start, end).await {
        Ok(bytes) => bytes,
        Err(FetchError::Timeout) => {
            return error(StatusCode::GATEWAY_TIMEOUT, "provider_timeout", head_only);
        }
        Err(FetchError::Provider(detail)) => {
            tracing::warn!(media = %meta.id, %detail, "local provider failed a block read");
            return error(StatusCode::BAD_GATEWAY, "provider_error", head_only);
        }
        Err(FetchError::Store(detail)) => {
            tracing::warn!(media = %meta.id, %detail, "local block cache failed");
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_unavailable",
                head_only,
            );
        }
    };

    let mut builder = Response::builder()
        .status(status)
        .header(
            "content-type",
            meta.content_type
                .as_deref()
                .unwrap_or("application/octet-stream"),
        )
        .header("accept-ranges", "bytes")
        .header("cache-control", format!("private, max-age={MAX_AGE_SECS}"))
        .header("access-control-allow-origin", "*")
        .header("content-length", bytes.len().to_string());
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header("content-range", content_range_value(start, end, size));
    }
    match head_only {
        true => builder.body(Body::empty()).expect("range status builds"),
        false => builder
            .body(Body::from(bytes))
            .expect("range status builds"),
    }
}

#[utoipa::path(
    method(get, head),
    path = "/api/media/local/{id}",
    params(
        ("id" = String, Path, description = "Local media id"),
        ("vt" = String, Query, description = "Viewer capability token"),
        ("uid" = String, Query, description = "Viewer user id")
    ),
    responses(
        (status = 200, description = "Full body", content_type = "application/octet-stream"),
        (status = 206, description = "Requested byte range", content_type = "application/octet-stream"),
        (status = 400, description = "Missing viewer id", body = serde_json::Value),
        (status = 403, description = "Missing or invalid viewer capability", body = serde_json::Value),
        (status = 404, description = "Unknown id or media not ready", body = serde_json::Value),
        (status = 410, description = "Provider offline; room viewers invalidated", body = serde_json::Value),
        (status = 416, description = "Unsatisfiable range", body = serde_json::Value),
        (status = 429, description = "Over a rate limit", body = serde_json::Value),
        (status = 500, description = "Store failure or missing peer address", body = serde_json::Value),
        (status = 502, description = "Provider answered with an error", body = serde_json::Value),
        (status = 504, description = "Provider read timed out", body = serde_json::Value)
    )
)]
async fn local_range_handler<S>(
    State(state): State<LocalRangeState<S>>,
    Path(media_id): Path<String>,
    Query(query): Query<LocalQuery>,
    method: Method,
    headers: HeaderMap,
    MaybePeer(peer): MaybePeer,
) -> Response
where
    S: LocalStore + Clone + Send + Sync + 'static,
{
    let range = headers
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    serve_local_range(
        &state,
        &media_id,
        query.vt.as_deref(),
        query.uid.as_deref(),
        peer,
        range.as_deref(),
        method == Method::HEAD,
    )
    .await
}

/// Route for `GET`/`HEAD /api/media/local/{id}`: per-IP 2400/min + per-viewer 1200/min (10x).
pub fn router<S>(state: LocalRangeState<S>) -> axum::Router
where
    S: LocalStore + Clone + Send + Sync + 'static,
{
    axum::Router::new()
        .route(
            "/api/media/local/{id}",
            get(local_range_handler::<S>).head(local_range_handler::<S>),
        )
        .layer(
            crate::ratelimit::http::keyed_limit(
                LOCAL_VIEWER_PER_MINUTE,
                LOCAL_VIEWER_BURST,
                LocalViewerExtractor,
            )
            .expect("local viewer constants are nonzero"),
        )
        .layer(crate::ratelimit::http::proxy_ip_limit())
        .with_state(state)
}
