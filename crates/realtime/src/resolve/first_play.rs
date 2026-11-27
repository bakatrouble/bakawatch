//! Resolve-on-first-play for imported items.
//!
//! An import adds one item per entry with `ingestStatus: resolving` and no
//! per-entry extract. `playlist:advance` onto such an item (or add/retry)
//! reports it through [`SyncOutcome::Resolve`](crate::resolve::live::SyncOutcome),
//! and [`resolve_item_once`] runs the single resolve: it re-loads the room, skips
//! items that are no longer `resolving`, takes the resolve lease with an
//! atomic `SET NX` so two concurrent advances trigger at most one resolve,
//! runs the resolver closure, mints through proxy mint, and saves. The lease loser —
//! or an advance onto a ready/error item — resolves nothing.
//!
//! Guard choice: the resolve lease (`media:ytdlp:resolve-lease:{room}:{item}`,
//! [`LeasesRepo`](bakawatch_store::repos::LeasesRepo)) is the single-flight
//! guard, taken with [`try_acquire`](bakawatch_store::repos::LeasesRepo::try_acquire)
//! (atomic `SET NX`). The item-state check (`resolving` + non-empty source URL)
//! is only a pre-filter, evaluated twice: once in the pure op (to decide
//! `Resolve` vs `Done`) and once after re-loading (the loser of a race sees
//! `ready` and skips). No item-state write is used as a lock; the lease is the
//! only atomic check-and-set. The lease is tracked in the reclaim SET, so a
//! crash mid-resolve is re-queued by resolve reclaim.

use std::future::Future;

use crate::config::WsConfig;
use crate::playlist::cmd::PlaylistCtx;
use crate::resolve::mint::MintTarget;
use crate::resolve::prepared::{apply_prepared, prepare_outcome};
use crate::room::store::room_state_update;
use bakawatch_egress::guard::{AllowList, DnsLookup};
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_media::ytdlp::HeartbeatGuard;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_store::Store;
use bakawatch_store::repos::leases::{
    encode_pending_member, fresh_lock_token, heartbeat_interval, lock_heartbeat_ttl_secs,
};
use bakawatch_store::valkey::keys;

/// What [`resolve_item_once`] did: the resolve ran and was saved, there was
/// nothing to do, or a store step failed.
pub enum ResolveOnce {
    /// The resolve ran (ready or error) and the room was saved; carries the
    /// saved state so the caller can snapshot without re-loading.
    Applied(Box<RoomState>),
    /// Missing room or item, no longer `resolving`, no source URL, or the
    /// lease was already held: no resolve ran and nothing was written.
    Skipped,
    /// A store step failed: the caller nacks `room:error` / `internal`.
    Failed,
}

/// Who a first-play resolve runs for, plus the mint inputs. Bundles the
/// [`resolve_item_once`] call site so it stays under the argument-count lint
/// (same reason [`MintTarget`](crate::resolve::mint::MintTarget) exists).
#[derive(Clone, Copy)]
pub struct FirstPlayTarget<'a> {
    /// Limits and timeouts (`room_*_limit`, `ytdlp_timeout_ms`).
    pub serve: &'a WsConfig,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemptions for the SSRF gate.
    pub allow: &'a AllowList,
    /// Action-log actor; `None` for system-driven resolves.
    pub actor_id: Option<&'a str>,
    /// Owning room.
    pub room_id: &'a str,
    /// Playlist item to resolve.
    pub item_id: &'a str,
}

/// Resolve one `resolving` item at most once: re-load, pre-filter on item
/// state, take the lease (`SET NX`), keep it renewed while `resolve`
/// runs, mint, save, and release the lease. `resolve` maps `(url, name)` to the outcome.
pub async fn resolve_item_once<D, F, Fut>(
    store: &Store,
    dns: &D,
    target: &FirstPlayTarget<'_>,
    resolve: F,
) -> ResolveOnce
where
    D: DnsLookup + Sync,
    F: FnOnce(String, Option<String>) -> Fut,
    Fut: Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send,
{
    let FirstPlayTarget {
        serve,
        allow,
        actor_id,
        room_id,
        item_id,
    } = *target;
    let state = match store.live.get_state(room_id).await {
        Ok(Some(state)) => state,
        Ok(None) => return ResolveOnce::Skipped,
        Err(_) => return ResolveOnce::Failed,
    };
    let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
        return ResolveOnce::Skipped;
    };
    if !item.is_lazy_remote() {
        return ResolveOnce::Skipped;
    }
    let url = item.source_url.clone();
    let name = (!item.name.trim().is_empty()).then(|| item.name.clone());
    let ttl = lock_heartbeat_ttl_secs(serve.ytdlp_timeout_ms);
    let token = fresh_lock_token();
    let lease_key = keys::ytdlp_resolve_lease(room_id, item_id);
    let member = encode_pending_member(room_id, item_id);
    match store.leases.try_acquire(&lease_key, &token, ttl).await {
        Err(_) => return ResolveOnce::Failed,
        Ok(false) => return ResolveOnce::Skipped,
        Ok(true) => {}
    }
    // Renew the lease for as long as the resolve runs: a slow yt-dlp call
    // must not outlive the TTL, or the reclaim pass would see no lease and
    // run the resolve a second time. Dropping the guard stops the renewals.
    let heartbeat = HeartbeatGuard::start(
        store.clone(),
        lease_key.clone(),
        token.clone(),
        ttl,
        heartbeat_interval(ttl),
    );
    if store
        .leases
        .track_pending(&member, ttl.saturating_mul(2))
        .await
        .is_err()
    {
        drop(heartbeat);
        let _ = store.leases.release_lease(&lease_key, &token).await;
        return ResolveOnce::Failed;
    }
    let outcome = resolve(url, name).await;
    let now = now_ms();
    let ctx = PlaylistCtx {
        actor_id,
        now_ms: now,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    let target = MintTarget {
        room_id: room_id.to_owned(),
        item_id: item_id.to_owned(),
        allow,
        now_ms: u64::try_from(now).unwrap_or(0),
    };
    // The mint runs before the write; the write applies the outcome to the
    // record re-read under the CAS, so a concurrent edit is not overwritten.
    let prepared = prepare_outcome(store, dns, outcome, &target).await;
    let saved = room_state_update(store, room_id, |fresh: &mut RoomState| {
        apply_prepared(fresh, item_id, &prepared, &ctx)
    })
    .await;
    drop(heartbeat);
    let _ = store.leases.release_lease(&lease_key, &token).await;
    let _ = store.leases.untrack_pending(&member).await;
    match saved {
        Ok((saved, ())) => ResolveOnce::Applied(Box::new(saved)),
        Err(_) => ResolveOnce::Failed,
    }
}
