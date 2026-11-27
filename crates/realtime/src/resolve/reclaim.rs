//! Re-queue handler for abandoned resolve leases.
//!
//! [`spawn_reclaim_task`](bakawatch_media::ytdlp::spawn_reclaim_task) finds
//! members of `media:ytdlp:pending-resolves` whose lease key is gone and hands
//! each `(room, item)` here. [`handle_abandoned_resolve`] loads the room
//! state: an item still `resolving` is re-run through the resolver plus
//! the proxy mint (exactly like [`playlist_live`](crate::resolve::live)),
//! anything else is dropped without a re-run. A failed re-run marks the item error
//! with reason [`RESOLVE_ABANDONED`](bakawatch_media::ytdlp::reclaim::RESOLVE_ABANDONED).
//! Every write goes through the room store and logs through the playlist
//! [`touch`](crate::playlist::cmd) helpers.
//! [`WsConfig::reclaim_task_interval`] ports `derivedResolveReclaimIntervalMs`
//! through [`reclaim_interval_ms`](bakawatch_media::ytdlp::reclaim::reclaim_interval_ms).

use bakawatch_egress::guard::AllowList;
use std::future::Future;
use std::time::Duration;

use crate::config::WsConfig;
use crate::playlist::cmd::{PlaylistCtx, apply_resolve_error, apply_resolved};
use crate::resolve::live::run_resolver;
use crate::room::store::room_state_update;
use bakawatch_egress::dns::SystemDns;
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_store::Store;
use bakawatch_store::repos::leases::{RESOLVE_ABANDONED, ReclaimDecision, reclaim_interval_ms};

/// The still-`resolving` item selected for a re-run, with its room state.
struct PendingResolve {
    url: String,
    name: Option<String>,
}

/// Load the room and pick `item_id` when still `resolving`; `Ok(None)` is a
/// drop, `Err(())` a failed load (mark the item error).
async fn load_pending_resolve(
    store: &Store,
    room_id: &str,
    item_id: &str,
) -> Result<Option<PendingResolve>, ()> {
    let state = match store.live.get_state(room_id).await {
        Ok(Some(state)) => state,
        Ok(None) => return Ok(None),
        Err(err) => {
            tracing::warn!(room = %room_id, item = %item_id, %err, "reclaim: room load failed");
            return Err(());
        }
    };
    let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
        return Ok(None);
    };
    if item.ingest_status != "resolving" {
        return Ok(None);
    }
    Ok(Some(PendingResolve {
        url: item.source_url.clone(),
        name: (!item.name.trim().is_empty()).then(|| item.name.clone()),
    }))
}

/// Re-run one abandoned resolve: `resolve` maps `(url, name)` to the resolve
/// outcome, minted before apply. A still-`resolving` item resolves-or-errors and
/// persists; anything else is dropped without a re-run or a write.
pub async fn handle_abandoned_resolve<F, Fut>(
    store: &Store,
    serve: &WsConfig,
    room_id: String,
    item_id: String,
    resolve: F,
) -> ReclaimDecision
where
    F: FnOnce(String, Option<String>) -> Fut,
    Fut: Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send,
{
    let pending = match load_pending_resolve(store, &room_id, &item_id).await {
        Ok(Some(pending)) => pending,
        Ok(None) => return ReclaimDecision::Dropped,
        Err(()) => return ReclaimDecision::MarkedError,
    };
    // No room snapshot is held across the resolve: the write re-reads the
    // record under the CAS and applies the outcome to it.
    let outcome = resolve(pending.url, pending.name).await;
    let ctx = PlaylistCtx {
        actor_id: None,
        now_ms: now_ms(),
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    let saved = room_state_update(store, &room_id, |fresh: &mut RoomState| {
        Ok::<ReclaimDecision, std::convert::Infallible>(if let Ok(media) = &outcome {
            apply_resolved(fresh, &item_id, media, &ctx)
                .map_or(ReclaimDecision::MarkedError, |()| ReclaimDecision::Requeued)
        } else {
            let _ = apply_resolve_error(fresh, &item_id, RESOLVE_ABANDONED, &ctx);
            ReclaimDecision::MarkedError
        })
    })
    .await;
    match saved {
        Ok((_, decision)) => decision,
        Err(err) => {
            tracing::warn!(room = %room_id, item = %item_id, %err, "reclaim: room save failed");
            ReclaimDecision::MarkedError
        }
    }
}

/// Live handler for `main.rs`: the resolver plus the proxy mint,
/// exactly as playlist runs it. Any failure — including an unavailable yt-dlp
/// binary — marks the item `resolve_abandoned`.
pub async fn handle_abandoned_resolve_live(
    store: &bakawatch_store::Store,
    serve: &WsConfig,
    room_id: String,
    item_id: String,
) -> ReclaimDecision {
    let target = crate::resolve::mint::MintTarget {
        room_id,
        item_id,
        allow: &AllowList::from(serve),
        now_ms: u64::try_from(now_ms()).unwrap_or(0),
    };
    Box::pin(crate::resolve::mint::handle_abandoned_resolve_with_mint(
        store,
        &SystemDns,
        serve,
        target,
        |url: String, name: Option<String>| async move {
            Box::pin(run_resolver(
                store,
                serve,
                &AllowList::from(serve),
                &url,
                name.as_deref(),
            ))
            .await
        },
    ))
    .await
}

impl WsConfig {
    /// Reclaim tick from `YTDLP_TIMEOUT_MS` (same port as resolve-lease).
    #[must_use]
    pub fn reclaim_task_interval(&self) -> Duration {
        Duration::from_millis(reclaim_interval_ms(self.ytdlp_timeout_ms))
    }
}
