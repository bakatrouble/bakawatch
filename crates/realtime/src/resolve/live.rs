//! Live playlist wiring: Live store + T19 resolver for the socket-kept
//! `playlist:*` commands (T12) — select, advance, and the player
//! write-backs. (Adds, reorder, remove, retry, and import run the
//! same pure reducers from the REST playlist handlers.)
//!
//! Pure ops live in [`crate::playlist::cmd`] and [`crate::playlist::advance`];
//! [`apply_sync_op`] applies every command except the resolver run and
//! reports whether resolution is needed ([`SyncOutcome::Resolve`]); the
//! transport drives it for both backends. Snapshots fan out to the room;
//! `room:error` goes back to the sender only. On the Fake (in-memory test)
//! backend the resolver never runs: add/retry leave the item `resolving`.

use crate::config::WsConfig;
use crate::dispatch::router::error_event;
use crate::dispatch::snapshot::build_snapshot_message;
use crate::playlist::advance::{ADVANCE_MESSAGE_TYPE, AdvanceOutcome, advance};
use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx};
use crate::playlist::player_writeback::{item_duration, item_error, item_title};
use crate::resolve::duration::{DurationJob, duration_job_for};
use crate::resolve::thumbnail::{ThumbnailJob, thumbnail_job_for};
use crate::room::store::RoomStateUpdateError;
use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_media::resolve::cors_probe::{CorsProbe, ReqwestTransport};
use bakawatch_media::resolve::{ResolveInput, resolve_media_source};
use bakawatch_media::sponsorblock::enrich_resolved;
use bakawatch_media::ytdlp::locked::{LockedExtractor, VideoCacheReader};
use bakawatch_media::ytdlp::{YtDlp, YtDlpConfig};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::PlaylistCommand;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::Store;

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

/// `PROXY_ALLOW_PRIVATE_HOSTS` exemptions for the SSRF gate. A malformed
/// config falls back to empty (fail-closed); startup validation rejects it.
#[must_use]
pub fn allowlist(serve: &WsConfig) -> AllowList {
    AllowList::from_entries(&serve.proxy_allow_private_hosts).unwrap_or_default()
}

// Apply one decoded playlist command without resolving. Pure state
// mutation + revision bump + action log; persistence and emission stay with
// the caller. `can_mutate` is the sender's mutation permission (from
// [`crate::room::gate::can_mutate`]): the `playlist:advance` op enforces it for
// `skip` and for uncorroborated `ended` reports, so both backends reject
// identically.
//
/// @channel /api/ws
/// Ask to jump the playlist to an item.
/// Always rejected: the queue has no click-to-play, so the server answers
/// `room:error` / `selection_locked`. The playing item moves only through
/// `playlist:advance`.
/// @tag playlist
/// @send PlaylistSelect: $PlaylistSelectMessage
/// @openapi message PlaylistSelect
/// name: playlist:select
pub fn apply_sync_op(
    state: &mut RoomState,
    cmd: &PlaylistCommand,
    ctx: &PlaylistCtx<'_>,
    can_mutate: bool,
) -> Result<SyncOutcome, PlaylistCmdError> {
    match cmd {
        PlaylistCommand::Select(_) => {
            // The queue has no click-to-play: the playing item
            // moves only through `playlist:advance`. The type stays
            // registered so senders get `selection_locked`, and the
            // Rust gate (here, both backends) enforces it, not the UI.
            Err(PlaylistCmdError::SelectLocked)
        }
        PlaylistCommand::Advance(msg) => {
            debug_assert_eq!(ADVANCE_MESSAGE_TYPE, "playlist:advance");
            match advance(state, &msg.item_id, msg.reason, ctx, can_mutate)? {
                AdvanceOutcome::Noop => Ok(SyncOutcome::Done),
                AdvanceOutcome::Advanced { index } => {
                    // `advance` returns `Advanced` only when `current_index + 1
                    // < len` held before removing the current item, so `index
                    // == current_index` is still in bounds afterwards. The
                    // fallback is dead by that proof; it reports `Done` (the
                    // advance already happened) instead of panicking.
                    let Some(item) = state.playlist.get(index) else {
                        debug_assert!(false, "advance left no current item");
                        return Ok(SyncOutcome::Done);
                    };
                    // Imported items sit at `resolving` until first play:
                    // resolve once, like add/retry. Local files carry no
                    // source URL (the provider publishes
                    // `local-media:ready`), so they stay Done.
                    if item.is_lazy_remote() {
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
        PlaylistCommand::ItemError(msg) => {
            item_error(state, &msg.item_id, &msg.error, ctx)?;
            Ok(SyncOutcome::Done)
        }
        PlaylistCommand::ItemDuration(msg) => {
            // Preferred order: `durationSeconds`, then the
            // `durationMs`/`duration` aliases, with no unit conversion.
            let secs = msg
                .duration_seconds
                .or(msg.duration_ms)
                .or(msg.duration)
                .ok_or(PlaylistCmdError::BadPayload)?;
            item_duration(state, &msg.item_id, secs, ctx)?;
            Ok(SyncOutcome::Done)
        }
        PlaylistCommand::ItemTitle(msg) => {
            item_title(state, &msg.item_id, &msg.title, ctx)?;
            Ok(SyncOutcome::Done)
        }
    }
}

/// Resolve one URL through the T19 pipeline. Returns the raw outcome;
/// [`persist_outcome`] mints relay plans before applying.
///
/// `pub` (not `pub(crate)`) so the API REST playlist path can run the
/// same resolver for add/retry follow-ups; the engine owns the signature.
/// Extracts run under the URL's cluster-wide lock ([`LockedExtractor`]).
pub async fn run_resolver(
    store: &Store,
    serve: &WsConfig,
    allow: &AllowList,
    url: &str,
    name: Option<&str>,
) -> Result<ResolvedMedia, ResolveFailure> {
    resolve_with(store, &serve.ytdlp, serve, allow, url, name).await
}

/// [`run_resolver`] with the shared yt-dlp cache bypassed: the extract hits
/// YouTube, not the Valkey video cache. The stale refresh uses this, because
/// a cached extract returns the same expired signed URLs it was refreshing.
///
/// # Errors
///
/// The same failures as [`run_resolver`].
pub async fn run_resolver_uncached(
    store: &Store,
    serve: &WsConfig,
    allow: &AllowList,
    url: &str,
    name: Option<&str>,
) -> Result<ResolvedMedia, ResolveFailure> {
    let mut ytdlp = serve.ytdlp.clone();
    ytdlp.valkey_url = None;
    resolve_with(store, &ytdlp, serve, allow, url, name).await
}

async fn resolve_with(
    store: &Store,
    ytdlp: &YtDlpConfig,
    serve: &WsConfig,
    allow: &AllowList,
    url: &str,
    name: Option<&str>,
) -> Result<ResolvedMedia, ResolveFailure> {
    let dns = SystemDns;
    let cors = CorsProbe::new(
        ReqwestTransport::with_upstream()
            .map_err(|e| ResolveFailure::MetadataFailed(format!("resolver unavailable: {e}")))?,
    );
    match Box::pin(YtDlp::build(ytdlp)).await {
        Ok(extractor) => {
            let cache = match ytdlp.valkey_url.as_deref() {
                Some(valkey_url) => VideoCacheReader::connect(valkey_url).await,
                None => None,
            };
            let locked = LockedExtractor::new(&extractor, store, ytdlp.timeout_ms, cache.as_ref());
            let mut resolved = resolve_media_source(ResolveInput {
                url,
                name,
                allow,
                dns: &dns,
                extractor: &locked,
                cors: &cors,
                jellyfin: &serve.jellyfin,
            })
            .await?;
            enrich_resolved(&mut resolved, url, serve.sponsorblock_base_url.as_deref()).await;
            Ok(resolved)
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
/// appear before its metadata finishes.
#[allow(
    clippy::too_many_arguments,
    reason = "playlist live entry point takes each backend and config handle"
)]
pub async fn begin_playlist_live(
    backend: &crate::hub::backend::RoomBackend,
    serve: &WsConfig,
    cmd: &PlaylistCommand,
    room_id: &str,
    actor_id: Option<&str>,
    now_ms: i64,
    can_mutate: bool,
) -> Result<(RoomState, SyncOutcome), Box<ServerMessage>> {
    let ctx = PlaylistCtx {
        actor_id,
        now_ms,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    let updated = backend
        .update_room(room_id, |state| apply_sync_op(state, cmd, &ctx, can_mutate))
        .await;
    match updated {
        Ok(ok) => {
            tracing::debug!(
                room = %bakawatch_telemetry::redact::redact("roomId", room_id),
                revision = ok.0.revision,
                "playlist command"
            );
            Ok(ok)
        }
        Err(RoomStateUpdateError::Mutate(e)) => Err(Box::new(e.event())),
        Err(RoomStateUpdateError::NotFound) => Err(Box::new(error_event("room_not_found", None))),
        Err(_) => Err(Box::new(error_event("internal", None))),
    }
}

/// Run the pending resolve for `item_id` after its resolving snapshot already
/// fanned out. Returns the final events only: `[snapshot]` when the resolve
/// applied (ready or error, same id), `[]` when skipped, `[room:error]` when
/// the store step failed. Single-flight through the N02 resolve lease. A
/// resolved item with no known duration also yields a duration probe job
///, and a frameable one a thumbnail job: both run in
/// the background after this returns, without blocking the resolve or the
/// add.
pub async fn finish_playlist_resolve(
    store: &Store,
    serve: &WsConfig,
    room_id: &str,
    actor_id: Option<&str>,
    item_id: &str,
) -> (
    Vec<ServerMessage>,
    Option<DurationJob>,
    Option<ThumbnailJob>,
) {
    let allow = allowlist(serve);
    let resolve_allow = allow.clone();
    let target = crate::resolve::first_play::FirstPlayTarget {
        serve,
        allow: &allow,
        actor_id,
        room_id,
        item_id,
    };
    let outcome = crate::resolve::first_play::resolve_item_once(
        store,
        &SystemDns,
        &target,
        |url: String, name: Option<String>| async move {
            Box::pin(run_resolver(
                store,
                serve,
                &resolve_allow,
                &url,
                name.as_deref(),
            ))
            .await
        },
    )
    .await;
    match outcome {
        crate::resolve::first_play::ResolveOnce::Applied(saved) => {
            let duration = duration_job_for(&saved, room_id, item_id);
            let job = thumbnail_job_for(&saved, room_id, item_id);
            (
                vec![build_snapshot_message(&saved, serve.youtube_iframe_default)],
                duration,
                job,
            )
        }
        crate::resolve::first_play::ResolveOnce::Skipped => (vec![], None, None),
        crate::resolve::first_play::ResolveOnce::Failed => {
            (vec![error_event("internal", None)], None, None)
        }
    }
}
