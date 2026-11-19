//! Live playlist wiring: Live store + T19 resolver for `playlist:*` (T12).
//!
//! Pure ops live in [`super::playlist_cmd`] and [`super::playlist_advance`];
//! [`apply_sync_op`] applies every command except the resolver run and
//! reports whether resolution is needed ([`SyncOutcome::Resolve`]); the
//! transport drives it for both backends. Snapshots fan out to the room;
//! `room:error` goes back to the sender only. On the Fake (in-memory test)
//! backend the resolver never runs: add/retry leave the item `resolving`.

use serde_json::Value;

use super::dispatch::router::error_event;
use super::dispatch::snapshot::build_snapshot_value;
use super::playlist_advance::{ADVANCE_MESSAGE_TYPE, AdvanceOutcome, advance, payload_reason};
use super::playlist_cmd::{
    PlaylistCmdError, PlaylistCtx, add_resolving, item_duration, item_error, item_title, remove,
    rename, reorder, retry_reset,
};
use super::playlist_duration::{DurationJob, duration_job_for};
use super::playlist_local::{add_local, parse_add_local};
use super::playlist_thumbnail::{ThumbnailJob, thumbnail_job_for};
use super::state::RoomState;
use super::store::{RoomStateUpdateError, room_state_update};
use crate::config::ServeConfig;
use crate::media::proxy::SystemDns;
use crate::media::resolve::ResolveFailure;
use crate::media::resolve::cors_probe::{CorsProbe, ReqwestTransport};
use crate::media::resolve::{ResolveInput, ResolvedMedia, resolve_media_source};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::DnsLookup;
use crate::media::ytdlp::{YtDlp, YtDlpConfig};
use crate::storage::valkey::Store;

/// What [`apply_sync_op`] did: finished, or needs the resolver run for an item.
#[derive(Debug)]
pub enum SyncOutcome {
    Done,
    Resolve {
        item_id: String,
        url: String,
        name: Option<String>,
    },
}

/// Required string field of a playlist payload.
fn payload_text<'a>(payload: &'a Value, key: &str) -> Result<&'a str, PlaylistCmdError> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .ok_or(PlaylistCmdError::BadPayload)
}

/// Required index field of a playlist payload.
fn payload_index(payload: &Value, key: &str) -> Result<usize, PlaylistCmdError> {
    let n = payload
        .get(key)
        .and_then(Value::as_u64)
        .ok_or(PlaylistCmdError::BadPayload)?;
    usize::try_from(n).map_err(|_| PlaylistCmdError::BadPayload)
}

/// `PROXY_ALLOW_PRIVATE_HOSTS` exemptions for the SSRF gate. A malformed
/// config falls back to empty (fail-closed); startup validation rejects it.
#[must_use]
pub fn allowlist(serve: &ServeConfig) -> AllowList {
    AllowList::from_entries(&serve.proxy_allow_private_hosts).unwrap_or_default()
}

/// Apply one playlist command without resolving. Pure state mutation +
/// revision bump + action log; persistence and emission stay with the caller.
/// `can_mutate` is the sender's mutation permission (from
/// [`super::gate::can_mutate`]): the `playlist:advance` op enforces it for
/// `skip` and for `ended` reports the server clock cannot corroborate, so
/// both backends reject identically (SYNC-151).
pub fn apply_sync_op(
    state: &mut RoomState,
    msg_type: &str,
    payload: &Value,
    ctx: &PlaylistCtx<'_>,
    dns: &dyn DnsLookup,
    allow: &AllowList,
    can_mutate: bool,
) -> Result<SyncOutcome, PlaylistCmdError> {
    match msg_type {
        "playlist:add:url" => {
            let url = payload
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let id = add_resolving(state, &url, name.as_deref(), ctx, dns, allow)?;
            Ok(SyncOutcome::Resolve {
                item_id: id,
                url,
                name,
            })
        }
        "playlist:add:local" => {
            // Local files never run the T19 resolver: the item stays
            // `resolving` until the provider publishes `local-media:ready`.
            let parsed = parse_add_local(payload)?;
            let caller = ctx.actor_id.unwrap_or_default().to_owned();
            add_local(state, &parsed, &caller, ctx)?;
            Ok(SyncOutcome::Done)
        }
        "playlist:retry" => {
            let item_id = payload_text(payload, "itemId")?.to_owned();
            retry_reset(state, &item_id, ctx)?;
            let (url, name) = state
                .playlist
                .iter()
                .find(|i| i.id == item_id)
                .map(|i| (i.source_url.clone(), Some(i.name.clone())))
                .unwrap_or_default();
            Ok(SyncOutcome::Resolve { item_id, url, name })
        }
        "playlist:select" => {
            // The queue has no click-to-play (SYNC-144): the playing item
            // moves only through `playlist:advance`. The type stays
            // registered so old clients get `selection_locked`, and the
            // Rust gate (here, both backends) enforces it, not the UI.
            Err(PlaylistCmdError::SelectLocked)
        }
        "playlist:advance" => {
            debug_assert_eq!(msg_type, ADVANCE_MESSAGE_TYPE);
            let item_id = payload_text(payload, "itemId")?.to_owned();
            let reason = payload_reason(payload)?;
            match advance(state, &item_id, reason, ctx, can_mutate)? {
                AdvanceOutcome::Noop => Ok(SyncOutcome::Done),
                AdvanceOutcome::Advanced { index } => {
                    let item = state
                        .playlist
                        .get(index)
                        .expect("advance leaves a current item");
                    // Imported items sit at `resolving` until first play:
                    // resolve once, like add/retry. Local files carry no
                    // source URL (the provider publishes
                    // `local-media:ready`), so they stay Done.
                    if item.ingest_status == "resolving" && !item.source_url.trim().is_empty() {
                        Ok(SyncOutcome::Resolve {
                            item_id: item.id.clone(),
                            url: item.source_url.clone(),
                            name: Some(item.name.clone()),
                        })
                    } else {
                        Ok(SyncOutcome::Done)
                    }
                }
            }
        }
        "playlist:reorder" => {
            let from = payload_index(payload, "from")?;
            reorder(state, from, payload_index(payload, "to")?, ctx)?;
            Ok(SyncOutcome::Done)
        }
        "playlist:rename" => {
            rename(
                state,
                payload_text(payload, "itemId")?,
                payload_text(payload, "name")?,
                ctx,
            )?;
            Ok(SyncOutcome::Done)
        }
        "playlist:remove" => {
            remove(state, payload_text(payload, "itemId")?, ctx)?;
            Ok(SyncOutcome::Done)
        }
        "playlist:item:error" => {
            item_error(
                state,
                payload_text(payload, "itemId")?,
                payload_text(payload, "error")?,
                ctx,
            )?;
            Ok(SyncOutcome::Done)
        }
        "playlist:item:duration" => {
            let secs = payload
                .get("durationSeconds")
                .or_else(|| payload.get("durationMs"))
                .or_else(|| payload.get("duration"))
                .and_then(Value::as_f64)
                .ok_or(PlaylistCmdError::BadPayload)?;
            item_duration(state, payload_text(payload, "itemId")?, secs, ctx)?;
            Ok(SyncOutcome::Done)
        }
        "playlist:item:title" => {
            item_title(
                state,
                payload_text(payload, "itemId")?,
                payload_text(payload, "title")?,
                ctx,
            )?;
            Ok(SyncOutcome::Done)
        }
        _ => Err(PlaylistCmdError::BadPayload),
    }
}

/// Resolve one URL through the T19 pipeline. Returns the raw outcome;
/// [`persist_outcome`] mints relay plans before applying.
pub(crate) async fn run_resolver(
    serve: &ServeConfig,
    allow: &AllowList,
    url: &str,
    name: Option<&str>,
) -> Result<ResolvedMedia, ResolveFailure> {
    let dns = SystemDns;
    let cors = CorsProbe::new(ReqwestTransport::with_upstream(serve));
    match YtDlp::build(&YtDlpConfig::from_serve(serve)).await {
        Ok(extractor) => {
            resolve_media_source(ResolveInput {
                url,
                name,
                allow,
                dns: &dns,
                extractor: &extractor,
                cors: &cors,
            })
            .await
        }
        Err(e) => Err(ResolveFailure::MetadataFailed(format!(
            "resolver unavailable: {e}"
        ))),
    }
}

/// Sync mutation only: persists the playlist op and returns the saved state
/// plus whether a resolve must run. `Err` is the direct `room:error`.
/// The caller fans out the resolving snapshot immediately and then awaits
/// [`finish_playlist_resolve`]: that split is what makes a new `add:url` row
/// appear before its metadata finishes (SYNC-148).
#[allow(clippy::too_many_arguments)]
pub async fn begin_playlist_live(
    store: &Store,
    serve: &ServeConfig,
    msg_type: &str,
    room_id: &str,
    payload: &Value,
    actor_id: Option<&str>,
    now_ms: i64,
    can_mutate: bool,
) -> Result<(RoomState, SyncOutcome), Value> {
    let ctx = PlaylistCtx {
        actor_id,
        now_ms,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    let allow = allowlist(serve);
    let updated = room_state_update(store, room_id, |state| {
        apply_sync_op(
            state, msg_type, payload, &ctx, &SystemDns, &allow, can_mutate,
        )
    })
    .await;
    match updated {
        Ok(ok) => {
            tracing::debug!(
                msg_type = %msg_type,
                room = %crate::telemetry::redact("roomId", room_id),
                revision = ok.0.revision,
                "playlist command"
            );
            Ok(ok)
        }
        Err(RoomStateUpdateError::Mutate(e)) => Err(e.event()),
        Err(RoomStateUpdateError::NotFound) => Err(error_event("room_not_found", None)),
        Err(_) => Err(error_event("internal", None)),
    }
}

/// Run the pending resolve for `item_id` after its resolving snapshot already
/// fanned out. Returns the final events only: `[snapshot]` when the resolve
/// applied (ready or error, same id), `[]` when skipped, `[room:error]` when
/// the store step failed. Single-flight through the N02 resolve lease. A
/// resolved item with no known duration also yields a duration probe job
/// (SYNC-152), and a frameable one a thumbnail job (SYNC-147): both run in
/// the background after this returns, without blocking the resolve or the
/// add.
pub async fn finish_playlist_resolve(
    store: &Store,
    serve: &ServeConfig,
    room_id: &str,
    actor_id: Option<&str>,
    item_id: &str,
) -> (Vec<Value>, Option<DurationJob>, Option<ThumbnailJob>) {
    let allow = allowlist(serve);
    let resolve_allow = allow.clone();
    let target = super::playlist_first_play::FirstPlayTarget {
        serve,
        allow: &allow,
        actor_id,
        room_id,
        item_id,
    };
    let outcome = super::playlist_first_play::resolve_item_once(
        store,
        store,
        store,
        &SystemDns,
        &target,
        |url: String, name: Option<String>| async move {
            run_resolver(serve, &resolve_allow, &url, name.as_deref()).await
        },
    )
    .await;
    match outcome {
        super::playlist_first_play::ResolveOnce::Applied(saved) => {
            let duration = duration_job_for(&saved, room_id, item_id);
            let job = thumbnail_job_for(&saved, room_id, item_id);
            (
                vec![build_snapshot_value(&saved, serve.youtube_iframe_default)],
                duration,
                job,
            )
        }
        super::playlist_first_play::ResolveOnce::Skipped => (vec![], None, None),
        super::playlist_first_play::ResolveOnce::Failed => {
            (vec![error_event("internal", None)], None, None)
        }
    }
}

/// Run one playlist C2S message against the Live store. Returns the S2C
/// events (snapshots fan out to the room; `room:error` goes back to the
/// sender) plus background jobs when a resolve just finished and the item
/// wants a duration probe (SYNC-152) or a server frame (SYNC-147): the
/// caller spawns them and fans out each stamped snapshot when it lands.
/// The sync mutation commits through [`room_state_update`]: concurrent
/// writers retry on the winner's record instead of last-writer-wins. A
/// resolve follow-up still loads and saves through
/// [`super::playlist_first_play::resolve_item_once`] (single-flight guarded
/// by the N02 lease), unchanged. `can_mutate` is the sender's mutation
/// permission, enforced by the advance op (SYNC-151).
#[allow(clippy::too_many_arguments)]
pub async fn handle_playlist_live(
    store: &Store,
    serve: &ServeConfig,
    msg_type: &str,
    room_id: &str,
    payload: &Value,
    actor_id: Option<&str>,
    now_ms: i64,
    can_mutate: bool,
) -> (Vec<Value>, Option<DurationJob>, Option<ThumbnailJob>) {
    let (state, outcome) = match begin_playlist_live(
        store, serve, msg_type, room_id, payload, actor_id, now_ms, can_mutate,
    )
    .await
    {
        Ok(ok) => ok,
        Err(event) => return (vec![event], None, None),
    };
    match outcome {
        SyncOutcome::Done => (
            vec![build_snapshot_value(&state, serve.youtube_iframe_default)],
            None,
            None,
        ),
        SyncOutcome::Resolve { item_id, .. } => {
            let (final_events, duration_job, thumbnail_job) =
                finish_playlist_resolve(store, serve, room_id, actor_id, &item_id).await;
            let mut events = vec![build_snapshot_value(&state, serve.youtube_iframe_default)];
            events.extend(final_events);
            (events, duration_job, thumbnail_job)
        }
    }
}

#[cfg(test)]
mod tests;
