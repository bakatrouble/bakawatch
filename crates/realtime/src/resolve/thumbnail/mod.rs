//! Thumbnail trigger and write-back for resolved items.
//!
//! [`thumbnail_job_for`] decides — purely — whether a freshly resolved item
//! needs a server thumbnail: the item is `ready`, carries no `thumbnailUrl`
//! yet, and its playable URL is a direct upstream `http(s)` URL (relay
//! items carry a same-origin `/api/media/proxy/{token}` URL that ffmpeg
//! must never read, and YouTube/Vimeo relay brands already have client-side
//! thumbnails). [`run_thumbnail_job`] performs one bounded generation and
//! persists the result through the fenced [`room_state_update`] write, so a
//! finished generation fans out with the next snapshot exactly like other
//! playlist mutations. Any failure is a no-op: no thumbnail, no item error.

use serde_json::{Value, json};

use crate::config::WsConfig;
use crate::room::state::now_ms;
use crate::room::store::room_state_update;
use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::thumbnail::keys::{thumbnail_key, thumbnail_url};
use bakawatch_media::thumbnail::{ThumbnailCache, generate_thumbnail};
use bakawatch_schema::room::{PlaylistItem, RoomState};
use bakawatch_store::Store;

/// Extra key carrying the served thumbnail on a playlist item. The snapshot
/// serializes `extra` flattened, so this surfaces as `thumbnailUrl` with no
/// struct change (records stored without it simply lack it).
pub const THUMBNAIL_URL_EXTRA: &str = "thumbnailUrl";

/// One pending generation: the room/item to stamp, the cache key derived
/// from the source URL, the playable URL ffmpeg reads, and the known
/// duration for the frame offset.
#[derive(Clone, Debug)]
pub struct ThumbnailJob {
    /// Owning room.
    pub room_id: String,
    /// Playlist item to stamp.
    pub item_id: String,
    /// Item source URL (staleness check before stamping).
    pub source_url: String,
    /// `sha256(source_url)` hex cache key.
    pub key: String,
    /// Direct upstream playable URL ffmpeg reads.
    pub fetch_url: String,
    /// Known duration (`durationSeconds` extra), for the frame offset.
    pub duration_secs: Option<f64>,
}

/// Served thumbnail for an item, if one was stamped.
#[must_use]
pub fn item_thumbnail_url(item: &PlaylistItem) -> Option<&str> {
    item.extra.get(THUMBNAIL_URL_EXTRA).and_then(Value::as_str)
}

/// True for direct upstream URLs ffmpeg may read. Same-origin proxy paths
/// (`/api/media/proxy/…`) and non-http schemes never qualify. Shared with
/// the duration probe, which reads the same URLs with ffprobe.
pub(crate) fn is_fetchable_playable(url: &str) -> bool {
    match url::Url::parse(url) {
        Ok(parsed) => parsed.scheme() == "http" || parsed.scheme() == "https",
        Err(_) => false,
    }
}

/// Build the generation job for a resolved item, or `None` when no
/// thumbnail is needed (not ready, already stamped, or nothing fetchable).
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "item durations are ms-scale; exact in f64."
)]
pub fn thumbnail_job_for(state: &RoomState, room_id: &str, item_id: &str) -> Option<ThumbnailJob> {
    let item = state.playlist.iter().find(|i| i.id == item_id)?;
    if item.ingest_status != "ready" || item_thumbnail_url(item).is_some() {
        return None;
    }
    if !is_fetchable_playable(&item.playable_url) {
        return None;
    }
    Some(ThumbnailJob {
        room_id: room_id.to_owned(),
        item_id: item.id.clone(),
        source_url: item.source_url.clone(),
        key: thumbnail_key(&item.source_url),
        fetch_url: item.playable_url.clone(),
        duration_secs: item.duration_ms().map(|ms| ms as f64 / 1000.0),
    })
}

/// Stamp a finished generation onto the item: `true` + revision bump when
/// `generated` and the item still wants this key, otherwise unchanged
/// (failure is a no-op: no thumbnail, no error on the item).
pub fn apply_thumbnail_result(
    state: &mut RoomState,
    item_id: &str,
    key: &str,
    generated: bool,
    now: i64,
) -> bool {
    if !generated {
        return false;
    }
    let Some(item) = state.playlist.iter_mut().find(|i| i.id == item_id) else {
        return false;
    };
    if item.ingest_status != "ready" || item_thumbnail_url(item).is_some() {
        return false;
    }
    item.extra
        .insert(THUMBNAIL_URL_EXTRA.to_owned(), json!(thumbnail_url(key)));
    state.structural_revision = state.structural_revision.saturating_add(1);
    state.updated_at = now;
    true
}

/// Mutation refusal for the fenced thumbnail write: the item is gone,
/// stale, or already stamped — nothing to persist.
#[derive(Debug)]
enum ThumbnailSkip {
    Skipped,
}

/// Run one bounded generation for `job` and persist the stamp. Returns the
/// saved room for the fan-out snapshot, or `None` when nothing changed
/// (already generating, generation failed, or the item moved on).
pub async fn run_thumbnail_job(
    store: &Store,
    serve: &WsConfig,
    job: &ThumbnailJob,
) -> Option<RoomState> {
    let cache = ThumbnailCache::shared();
    let dest = cache.path_for_key(&job.key)?;
    // Single-flight per item: a concurrent request for the same item does
    // not start a second generation.
    let _guard = cache.try_acquire(&job.key)?;
    if cache.cached_path(&job.key).is_none() && !generate_into_cache(job, serve, &dest).await {
        return None;
    }
    let expected_source = job.source_url.clone();
    let key = job.key.clone();
    let item_id = job.item_id.clone();
    match room_state_update(store, &job.room_id, |state: &mut RoomState| {
        stamp_thumbnail(state, &item_id, &expected_source, &key)
    })
    .await
    {
        Ok((saved, ())) => Some(saved),
        Err(e) => {
            tracing::debug!(error = %e, "thumbnail stamp write skipped");
            None
        }
    }
}

/// Generate the JPEG for `job` into `dest`; `false` (with a log) on failure.
async fn generate_into_cache(job: &ThumbnailJob, serve: &WsConfig, dest: &std::path::Path) -> bool {
    let allow = AllowList::from_entries(&serve.proxy_allow_private_hosts).unwrap_or_default();
    match generate_thumbnail(&job.fetch_url, job.duration_secs, dest, &allow, &SystemDns).await {
        Ok(source) => {
            log_generated(job, &source);
            true
        }
        Err(e) => {
            log_generation_failed(job, &e);
            false
        }
    }
}

/// Log a finished generation with its source.
fn log_generated(job: &ThumbnailJob, source: &impl std::fmt::Debug) {
    tracing::debug!(
        room = %bakawatch_telemetry::redact::redact("roomId", &job.room_id),
        item = %job.item_id,
        source = ?source,
        "thumbnail generated"
    );
}

/// Log a failed generation.
fn log_generation_failed(job: &ThumbnailJob, error: &impl std::fmt::Debug) {
    tracing::debug!(
        room = %bakawatch_telemetry::redact::redact("roomId", &job.room_id),
        item = %job.item_id,
        error = ?error,
        "thumbnail generation failed; leaving the item without a thumbnail"
    );
}

/// Stamp the generated thumbnail onto the freshly loaded item, refusing when
/// it is gone or its source URL changed.
fn stamp_thumbnail(
    state: &mut RoomState,
    item_id: &str,
    expected_source: &str,
    key: &str,
) -> Result<(), ThumbnailSkip> {
    let fresh = state
        .playlist
        .iter()
        .find(|i| i.id == item_id)
        .filter(|i| i.source_url == expected_source);
    if fresh.is_none() {
        return Err(ThumbnailSkip::Skipped);
    }
    if apply_thumbnail_result(state, item_id, key, true, now_ms()) {
        Ok(())
    } else {
        Err(ThumbnailSkip::Skipped)
    }
}

#[cfg(test)]
mod tests;
