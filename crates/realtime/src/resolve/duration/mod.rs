//! Duration write-back for resolved items with no known length.
//!
//! [`duration_job_for`] decides — purely — whether a freshly resolved item
//! needs a server duration probe: the item is `ready`, carries no known
//! duration ([`durationSeconds`/`durationMs` extra), is not a live broadcast,
//! and its playable URL is a direct upstream `http(s)` URL (relay items carry
//! a same-origin `/api/media/proxy/{token}` URL that ffprobe must never
//! read; YouTube/Vimeo items whose duration yt-dlp already gives carry
//! `durationSeconds`, so the known-duration rule excludes them).
//! [`run_duration_job`] performs one bounded ffprobe read and persists the
//! result through [`item_duration`](crate::playlist::player_writeback::item_duration),
//! the same write path as the client's `playlist:item:duration` write-back,
//! so it persists and fans out a snapshot with no new wire message. Any
//! failure is a no-op: the item is left unchanged.
//!
//! Probing runs once per item in the background after resolve (see the
//! trigger in [`crate::resolve::live`]), like the thumbnail job
//! ([`crate::resolve::thumbnail`]); the fetchable-URL check is shared with
//! it rather than copied.

use crate::config::WsConfig;
use crate::playlist::cmd::PlaylistCtx;
use crate::playlist::player_writeback::item_duration;
use crate::resolve::thumbnail::is_fetchable_playable;
use crate::room::playback::item_duration_ms;
use crate::room::state::now_ms;
use crate::room::store::room_state_update;
use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::duration::probe_duration;
use bakawatch_schema::room::RoomState;
use bakawatch_store::Store;

/// Extra key carrying the probed duration, shared with the client
/// write-back and the resolver stamp.
pub const DURATION_SECONDS_EXTRA: &str = "durationSeconds";

/// One pending probe: the room/item to stamp, the source URL (staleness
/// check before stamping), and the direct upstream playable ffprobe reads.
#[derive(Clone, Debug)]
pub struct DurationJob {
    /// Owning room.
    pub room_id: String,
    /// Playlist item to stamp.
    pub item_id: String,
    /// Item source URL (staleness check before stamping).
    pub source_url: String,
    /// Direct upstream playable URL ffprobe reads.
    pub fetch_url: String,
}

/// Known item length in seconds, if any: `durationSeconds` or `durationMs`
/// extras, reusing the playback duration source so the probe, the seek clamp,
/// and the `ended` check agree on what "known" means.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "item durations are ms-scale; exact in f64."
)]
pub fn known_duration_secs(item: &bakawatch_schema::room::PlaylistItem) -> Option<f64> {
    item_duration_ms(item).map(|ms| ms as f64 / 1000.0)
}

/// Build the probe job for a resolved item, or `None` when no probe is
/// needed (not ready, duration already known, live, or nothing fetchable).
/// Each reason is a no-probe case: known durations (including yt-dlp's for
/// YouTube/Vimeo) are never re-probed, and relay proxy paths never qualify.
#[must_use]
pub fn duration_job_for(state: &RoomState, room_id: &str, item_id: &str) -> Option<DurationJob> {
    let item = state.playlist.iter().find(|i| i.id == item_id)?;
    if item.ingest_status != "ready" || known_duration_secs(item).is_some() {
        return None;
    }
    if item.is_live() {
        return None;
    }
    if !is_fetchable_playable(&item.playable_url) {
        return None;
    }
    Some(DurationJob {
        room_id: room_id.to_owned(),
        item_id: item.id.clone(),
        source_url: item.source_url.clone(),
        fetch_url: item.playable_url.clone(),
    })
}

/// Stamp a probed duration onto the item: `true` plus a revision bump when
/// the item still wants it, otherwise unchanged (unknown item, stale
/// generation, or a duration that landed meanwhile — a failed probe never
/// reaches here, so the item is untouched on failure).
pub fn apply_duration_result(state: &mut RoomState, item_id: &str, secs: f64, now: i64) -> bool {
    if !secs.is_finite() || secs <= 0.0 {
        return false;
    }
    let Some(item) = state.playlist.iter_mut().find(|i| i.id == item_id) else {
        return false;
    };
    if item.ingest_status != "ready" || known_duration_secs(item).is_some() {
        return false;
    }
    item.extra
        .insert(DURATION_SECONDS_EXTRA.to_owned(), serde_json::json!(secs));
    state.structural_revision = state.structural_revision.saturating_add(1);
    state.updated_at = now;
    true
}

/// Mutation refusal for the fenced duration write: the item is gone, stale,
/// or already has a duration — nothing to persist.
#[derive(Debug)]
enum DurationSkip {
    Skipped,
}

/// Run one bounded probe for `job` and persist the stamp through the
/// existing item-duration write path. Returns the saved room for the fan-out
/// snapshot, or `None` when nothing changed (probe failed, or the item moved
/// on or gained a duration meanwhile).
pub async fn run_duration_job(
    store: &Store,
    serve: &WsConfig,
    job: &DurationJob,
) -> Option<RoomState> {
    let secs = probe_secs(job, serve).await?;
    let expected_source = job.source_url.clone();
    let item_id = job.item_id.clone();
    let ctx = PlaylistCtx {
        actor_id: None,
        now_ms: now_ms(),
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    match room_state_update(store, &job.room_id, |state: &mut RoomState| {
        stamp_duration(state, &item_id, &expected_source, secs, &ctx)
    })
    .await
    {
        Ok((saved, ())) => Some(saved),
        Err(e) => {
            tracing::debug!(error = %e, "duration stamp write skipped");
            None
        }
    }
}

/// Probe `job`'s playable URL; `None` (with a log) when the probe failed.
async fn probe_secs(job: &DurationJob, serve: &WsConfig) -> Option<f64> {
    let allow = AllowList::from_entries(&serve.proxy_allow_private_hosts).unwrap_or_default();
    match probe_duration(&job.fetch_url, &allow, &SystemDns).await {
        Ok(secs) => Some(secs),
        Err(e) => {
            tracing::debug!(
                room = %bakawatch_telemetry::redact::redact("roomId", &job.room_id),
                item = %job.item_id,
                error = %e,
                "duration probe failed; leaving the item unchanged"
            );
            None
        }
    }
}

/// Write the probed duration onto the freshly loaded item, refusing when the
/// item is gone, its source URL changed, or a duration landed meanwhile.
fn stamp_duration(
    state: &mut RoomState,
    item_id: &str,
    expected_source: &str,
    secs: f64,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), DurationSkip> {
    let fresh = state
        .playlist
        .iter()
        .find(|i| i.id == item_id)
        .filter(|i| i.source_url == expected_source)
        .filter(|i| known_duration_secs(i).is_none());
    if fresh.is_none() {
        return Err(DurationSkip::Skipped);
    }
    item_duration(state, item_id, secs, ctx).map_err(|_| DurationSkip::Skipped)
}

#[cfg(test)]
mod tests;
