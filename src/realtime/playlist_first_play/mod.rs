//! Resolve-on-first-play for imported items (S10, PLAN §2.9).
//!
//! An import adds one item per entry with `ingestStatus: resolving` and no
//! per-entry extract. `playlist:select` points `currentIndex` at such an item;
//! [`apply_sync_op`](super::playlist_live::apply_sync_op) reports that select
//! as [`SyncOutcome::Resolve`](super::playlist_live::SyncOutcome), and
//! [`resolve_item_once`] runs the single resolve: it re-loads the room, skips
//! items that are no longer `resolving`, takes the N02 resolve lease with an
//! atomic `SET NX` so two concurrent selects trigger at most one resolve,
//! runs the resolver closure, mints through S05, and saves. The lease loser —
//! or a select of a ready/error item — resolves nothing.
//!
//! Guard choice: the N02 resolve lease (`media:ytdlp:resolve-lease:{room}:{item}`,
//! [`LeaseBackend`](crate::media::ytdlp::lease::LeaseBackend)) is the single-flight
//! guard, taken with [`try_acquire`](crate::media::ytdlp::lock::LockBackend::try_acquire)
//! (atomic `SET NX`). The item-state check (`resolving` + non-empty source URL)
//! is only a pre-filter, evaluated twice: once in the pure op (to decide
//! `Resolve` vs `Done`) and once after re-loading (the loser of a race sees
//! `ready` and skips). No item-state write is used as a lock; the lease is the
//! only atomic check-and-set. The lease is tracked in the reclaim SET, so a
//! crash mid-resolve is re-queued by N05.

use std::future::Future;

use super::playlist_cmd::PlaylistCtx;
use super::playlist_mint::{MintTarget, finalize_resolve};
use super::playlist_reclaim::ReclaimRoomStore;
use super::state::{RoomState, now_ms};
use crate::config::ServeConfig;
use crate::media::proxy::store::TokenStore;
use crate::media::resolve::{ResolveFailure, ResolvedMedia};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::DnsLookup;
use crate::media::ytdlp::lease::{LeaseBackend, encode_pending_member};
use crate::media::ytdlp::lock::{fresh_lock_token, lock_heartbeat_ttl_secs};
use crate::store::keys;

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

/// Who a first-play resolve runs for, plus the S05 mint inputs. Bundles the
/// [`resolve_item_once`] call site so it stays under the argument-count lint
/// (same reason [`MintTarget`](super::playlist_mint::MintTarget) exists).
#[derive(Clone, Copy)]
pub struct FirstPlayTarget<'a> {
    /// Limits and timeouts (`room_*_limit`, `ytdlp_timeout_ms`).
    pub serve: &'a ServeConfig,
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
/// state, take the N02 lease (`SET NX`), run `resolve`, mint (S05), save,
/// and release the lease. `resolve` maps `(url, name)` to the T19 outcome.
pub async fn resolve_item_once<R, L, T, D, F, Fut>(
    rooms: &R,
    leases: &L,
    tokens: &T,
    dns: &D,
    target: &FirstPlayTarget<'_>,
    resolve: F,
) -> ResolveOnce
where
    R: ReclaimRoomStore + Sync,
    L: LeaseBackend,
    T: TokenStore,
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
    let mut state = match rooms.load_room(room_id).await {
        Ok(Some(state)) => state,
        Ok(None) => return ResolveOnce::Skipped,
        Err(_) => return ResolveOnce::Failed,
    };
    let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
        return ResolveOnce::Skipped;
    };
    if item.ingest_status != "resolving" || item.source_url.trim().is_empty() {
        return ResolveOnce::Skipped;
    }
    let url = item.source_url.clone();
    let name = (!item.name.trim().is_empty()).then(|| item.name.clone());
    let ttl = lock_heartbeat_ttl_secs(serve.ytdlp_timeout_ms);
    let token = fresh_lock_token();
    let lease_key = keys::ytdlp_resolve_lease(room_id, item_id);
    let member = encode_pending_member(room_id, item_id);
    match leases.try_acquire(&lease_key, &token, ttl).await {
        Err(_) => return ResolveOnce::Failed,
        Ok(false) => return ResolveOnce::Skipped,
        Ok(true) => {}
    }
    if leases
        .track_pending(&member, ttl.saturating_mul(2))
        .await
        .is_err()
    {
        let _ = leases.release_lease(&lease_key, &token).await;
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
    let saved = finalize_resolve(&mut state, tokens, dns, outcome, &ctx, &target)
        .await
        .is_ok()
        && rooms.save_room(&state).await.is_ok();
    let _ = leases.release_lease(&lease_key, &token).await;
    let _ = leases.untrack_pending(&member).await;
    if saved {
        ResolveOnce::Applied(Box::new(state))
    } else {
        ResolveOnce::Failed
    }
}

#[cfg(test)]
mod tests;
