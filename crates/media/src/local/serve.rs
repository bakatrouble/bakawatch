//! Serving a local file's bytes to a viewer: check the capability, the file's
//! readiness, and the owner's presence; parse the range; read the blocks from
//! the cache or from the provider. The api maps the outcome to HTTP.

use std::net::IpAddr;
use std::time::Duration;

use bakawatch_schema::shared::FanoutEvent;
use tokio::sync::broadcast;

use super::hls::{master_playlist_text, variant_playlist_text};
use super::range::{ParsedRange, RangeError, parse_range_header};
use super::relay::{PendingChunks, ProviderTable};
use super::viewer::{ValidateOutcome, validate_viewer_capability};
use super::{ChunkError, MAX_SINGLE_READ_BYTES, local_media_read_event_for};
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_store::Store;
use bakawatch_store::media::LocalMediaMeta;

/// What a range read needs: the store, the fan-out to ask the owner's
/// provider for blocks, the pending reads, the provider presence, and how
/// long to wait for a provider block.
#[derive(Clone, Debug)]
pub struct RangeService {
    /// Metadata, capabilities, and the block cache.
    pub store: Store,
    /// Publishes the block read request to the room (the realtime fan-out's
    /// sender).
    pub events: broadcast::Sender<FanoutEvent>,
    /// Parked block reads, completed by the provider's chunks.
    pub pending: PendingChunks,
    /// Which owner sockets currently serve which media.
    pub providers: ProviderTable,
    /// How long a provider block read may take.
    pub provider_timeout: Duration,
    /// Resolves the viewer's client address behind a trusted proxy (the api
    /// routes call it before passing the address to [`serve`]).
    pub client_ip: ClientIpExtractor,
}

/// Why a read was refused. `RangeNotSatisfiable` carries the file size for the
/// `Content-Range` header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeRefusal {
    /// Missing viewer token or identity, or the token does not check out.
    InvalidCapability,
    /// The peer address is not known for this request.
    ConnectInfoMissing,
    /// No such media.
    NotFound,
    /// The metadata or capability store failed.
    StoreUnavailable,
    /// The media has no size or is not ready.
    NotReady,
    /// The owner's provider is offline.
    OwnerOffline,
    /// The requested range does not fit the file.
    RangeNotSatisfiable {
        /// File size in bytes.
        size: u64,
    },
    /// The provider did not answer in time.
    ProviderTimeout,
    /// The provider reported an error.
    ProviderError,
}

/// Whether the response is the whole file or a range of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeKind {
    /// The whole file (`200`).
    Full,
    /// A byte range (`206`).
    Partial,
}

/// A read that may be served.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServedRange {
    /// Full or partial.
    pub kind: RangeKind,
    /// First byte (inclusive).
    pub start: u64,
    /// Last byte (inclusive).
    pub end: u64,
    /// File size in bytes.
    pub size: u64,
    /// Stored MIME type, when set.
    pub content_type: Option<String>,
    /// The bytes `start..=end`.
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
enum FetchError {
    Timeout,
    Provider(String),
    Store(String),
}

/// Byte span a read resolves to: whole file or one clamped range.
#[derive(Clone, Copy, Debug)]
struct PlannedSpan {
    kind: RangeKind,
    start: u64,
    end: u64,
}

/// Parse the requested range against `size` and clamp a partial span to one
/// read's worth of bytes.
fn planned_span(range: Option<&str>, size: u64) -> Result<PlannedSpan, RangeRefusal> {
    let (kind, start, mut end) = match parse_range_header(range, size) {
        Ok(ParsedRange::Full) => (RangeKind::Full, 0, size - 1),
        Ok(ParsedRange::Ranged { start, end }) => (RangeKind::Partial, start, end),
        Err(RangeError::Unsatisfiable) => {
            return Err(RangeRefusal::RangeNotSatisfiable { size });
        }
    };
    if kind == RangeKind::Partial && end - start + 1 > MAX_SINGLE_READ_BYTES {
        end = start + MAX_SINGLE_READ_BYTES - 1;
    }
    Ok(PlannedSpan { kind, start, end })
}

/// Log a provider block-read failure.
fn log_provider_failure(media: &str, detail: &str) {
    tracing::warn!(media = %media, %detail, "local provider failed a block read");
}

/// Log a block-cache failure.
fn log_cache_failure(media: &str, detail: &str) {
    tracing::warn!(media = %media, %detail, "local block cache failed");
}

/// Read the span's bytes, mapping a fetch failure to its refusal and logging
/// the provider/cache details.
async fn fetch_span(
    service: &RangeService,
    meta: &LocalMediaMeta,
    span: PlannedSpan,
) -> Result<Vec<u8>, RangeRefusal> {
    match fetch_bytes(service, meta, span.start, span.end).await {
        Ok(bytes) => Ok(bytes),
        Err(FetchError::Timeout) => Err(RangeRefusal::ProviderTimeout),
        Err(FetchError::Provider(detail)) => {
            log_provider_failure(&meta.id, &detail);
            Err(RangeRefusal::ProviderError)
        }
        Err(FetchError::Store(detail)) => {
            log_cache_failure(&meta.id, &detail);
            Err(RangeRefusal::StoreUnavailable)
        }
    }
}

/// Serve `range` of the media `media_id` to the viewer identified by `uid`
/// with capability `vt`, from `client_ip`. Missing values are refusals.
///
/// # Errors
/// [`RangeRefusal`] for the refusal the api maps to a status.
pub async fn serve(
    service: &RangeService,
    media_id: &str,
    vt: Option<&str>,
    uid: Option<&str>,
    client_ip: Option<IpAddr>,
    range: Option<&str>,
) -> Result<ServedRange, RangeRefusal> {
    let meta = gate(service, media_id, vt, uid, client_ip).await?;
    let size = meta.size_bytes.unwrap_or(0);
    let span = planned_span(range, size)?;
    let bytes = fetch_span(service, &meta, span).await?;
    Ok(ServedRange {
        kind: span.kind,
        start: span.start,
        end: span.end,
        size,
        content_type: meta.content_type,
        bytes,
    })
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "caller clamps the span to MAX_SINGLE_READ_BYTES; block offsets fit usize."
)]
async fn fetch_bytes(
    service: &RangeService,
    meta: &LocalMediaMeta,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, FetchError> {
    let mut assembled = Vec::with_capacity((end - start + 1) as usize);
    for block_start in super::blocks_for_range(start, end) {
        let block = match service.store.media.block_get(&meta.id, block_start).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => read_block_from_provider(service, meta, block_start).await?,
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

async fn read_block_from_provider(
    service: &RangeService,
    meta: &LocalMediaMeta,
    block_start: u64,
) -> Result<Vec<u8>, FetchError> {
    use super::BLOCK_BYTES;

    let size = meta.size_bytes.ok_or(FetchError::Timeout)?;
    let end = (block_start + BLOCK_BYTES - 1).min(size - 1);
    let (request_id, rx) = service.pending.begin(&meta.room_id, &meta.id);
    // Addressed to the owner's sockets only: other members never see it.
    // Dropped when no socket is subscribed: the read then times out.
    let _ = service.events.send(FanoutEvent::room_target(
        &meta.room_id,
        &meta.owner_user_id,
        local_media_read_event_for(
            &meta.room_id,
            &meta.owner_user_id,
            &request_id,
            &meta.id,
            block_start,
            end,
        ),
    ));
    let result = tokio::time::timeout(service.provider_timeout, rx).await;
    service.pending.cancel(&request_id);
    match result {
        Err(_) | Ok(Err(_) | Ok(Err(ChunkError::Timeout))) => Err(FetchError::Timeout),
        Ok(Ok(Err(ChunkError::Provider(message)))) => Err(FetchError::Provider(message)),
        Ok(Ok(Ok(bytes))) => {
            if bytes.is_empty() {
                return Err(FetchError::Timeout);
            }
            service
                .store
                .media
                .block_put(&meta.id, block_start, &bytes)
                .await
                .map_err(|e| FetchError::Store(e.to_string()))?;
            Ok(bytes)
        }
    }
}

/// The checks every read and playlist needs before any byte or text goes out:
/// the capability, the store's record, the readiness, and the owner's
/// presence. Returns the record on success.
///
/// # Errors
/// [`RangeRefusal`] for the first check that fails.
pub async fn gate(
    service: &RangeService,
    media_id: &str,
    vt: Option<&str>,
    uid: Option<&str>,
    client_ip: Option<IpAddr>,
) -> Result<LocalMediaMeta, RangeRefusal> {
    let (Some(vt), Some(uid)) = (vt, uid) else {
        return Err(RangeRefusal::InvalidCapability);
    };
    let Some(ip) = client_ip else {
        return Err(RangeRefusal::ConnectInfoMissing);
    };
    let meta = match service.store.media.meta_get(media_id).await {
        Ok(Some(meta)) => meta,
        Ok(None) => return Err(RangeRefusal::NotFound),
        Err(_) => return Err(RangeRefusal::StoreUnavailable),
    };
    if !meta.ready || meta.size_bytes.unwrap_or(0) == 0 {
        return Err(RangeRefusal::NotReady);
    }
    match validate_viewer_capability(&service.store, &meta.room_id, uid, vt, &ip.to_string()).await
    {
        Ok(ValidateOutcome::Valid) => {}
        Ok(ValidateOutcome::Invalid) => return Err(RangeRefusal::InvalidCapability),
        Err(_) => return Err(RangeRefusal::StoreUnavailable),
    }
    // The capability stays valid while the owner is away: the answer is the
    // owner-offline 410, not a 403, and the viewer resumes without a remint
    // once the owner's provider is back.
    if !service.providers.is_online(&meta.room_id, &meta.id) {
        return Err(RangeRefusal::OwnerOffline);
    }
    Ok(meta)
}

/// Why an HLS playlist was refused: the shared gate, or the variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HlsRefusal {
    /// A check in [`gate`] failed.
    Gate(RangeRefusal),
    /// The requested variant is not part of this media.
    VariantNotFound,
    /// The variant exists but its size is not known yet.
    NotReady,
}

/// The master playlist for `media_id`.
///
/// # Errors
/// [`RangeRefusal`] when the gate refuses.
pub async fn master_playlist(
    service: &RangeService,
    media_id: &str,
    vt: Option<&str>,
    uid: Option<&str>,
    client_ip: Option<IpAddr>,
) -> Result<String, RangeRefusal> {
    let meta = gate(service, media_id, vt, uid, client_ip).await?;
    let (Some(vt), Some(uid)) = (vt, uid) else {
        return Err(RangeRefusal::InvalidCapability);
    };
    Ok(master_playlist_text(
        &meta.id,
        meta.content_type.as_deref(),
        meta.abr.as_ref(),
        vt,
        uid,
    ))
}

/// The playlist for one variant of `media_id` (or the file itself when
/// `variant_id` is the media id).
///
/// # Errors
/// [`HlsRefusal`] when the gate refuses, the variant is unknown, or it is not
/// ready.
pub async fn variant_playlist(
    service: &RangeService,
    media_id: &str,
    variant_id: &str,
    vt: Option<&str>,
    uid: Option<&str>,
    client_ip: Option<IpAddr>,
) -> Result<String, HlsRefusal> {
    let meta = gate(service, media_id, vt, uid, client_ip)
        .await
        .map_err(HlsRefusal::Gate)?;
    let (Some(vt), Some(uid)) = (vt, uid) else {
        return Err(HlsRefusal::Gate(RangeRefusal::InvalidCapability));
    };
    let (file_id, size, duration) = match meta.abr.as_ref() {
        Some(abr) => match abr.variants.iter().find(|v| v.local_media_id == variant_id) {
            Some(variant) => match variant.size_bytes {
                Some(size) if size > 0 => (variant.local_media_id.clone(), size, abr.duration_sec),
                _ => return Err(HlsRefusal::NotReady),
            },
            None => return Err(HlsRefusal::VariantNotFound),
        },
        None if variant_id == meta.id => (
            meta.id.clone(),
            meta.size_bytes.unwrap_or(0),
            super::hls::SEGMENT_SECS,
        ),
        None => return Err(HlsRefusal::VariantNotFound),
    };
    if size == 0 {
        return Err(HlsRefusal::NotReady);
    }
    Ok(variant_playlist_text(&file_id, size, duration, vt, uid))
}
