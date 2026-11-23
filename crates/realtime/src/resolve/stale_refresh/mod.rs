//! Stale upstream refresh for the media proxy.
//!
//! YouTube-style signed URLs die after a few hours, so a proxied item starts
//! answering upstream 401/403. The proxy handler answers that first request
//! with 409 `upstream_expired` and fires
//! [`StaleRefreshHook`](bakawatch_media::proxy::StaleRefreshHook); this module is
//! the real hook. On a 401/403 for a payload carrying `room_id` and
//! `media_id`, it re-resolves the item's `source_url` through the same
//! [`run_resolver`](crate::resolve::live::run_resolver) the playlist add path
//! uses, mints the fresh playable through the same
//! [`mint_playable_url`](crate::resolve::mint::mint_playable_url) the playlist
//! add path uses, stamps the item, and fans out `room:snapshot` so viewers
//! pick up the new playable URL (the player reloads its source when the URL
//! changes). The first 409 stands, so the client retries against the new
//! source.
//!
//! Loop protection: a second stale response for the same `(room, item)`
//! within [`STALE_REFRESH_COOLDOWN_MS`] starts no new refresh. Cooldowns live
//! in a bounded in-memory map keyed by room and item (per process; a second
//! process may run one redundant refresh). A payload without `room_id` or
//! `media_id` never refreshes (409 stands, debug log). The refresh always
//! runs in a spawned task, never blocking the 409.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::config::WsConfig;
use crate::dispatch::snapshot::build_snapshot_value;
use crate::playlist::cmd::{PlaylistCtx, touch};
use crate::resolve::live::{allowlist, run_resolver};
use crate::resolve::mint::{MintTarget, mint_playable_url};
use crate::room::state::now_ms;
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_media::url_safety::guard::{AllowList, DnsLookup};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;

use crate::hub::fanout::Fanout;
use bakawatch_store::Store;
use bakawatch_store::seams::ReclaimRoomStore;
use bakawatch_store::tokens::{ProxyPayload, StaleRefreshHook, TokenStore};

/// Cooldown between two refreshes of the same item (60 s): a second stale
/// response inside this window starts no new refresh.
pub const STALE_REFRESH_COOLDOWN_MS: u64 = 60_000;

/// Upper bound on tracked `(room, item)` cooldown entries; the map is
/// pruned to recent entries past this size.
pub const STALE_REFRESH_TRACKED_MAX: usize = 1024;

/// Injectable clock (unix millis) behind the cooldown. Production reads the
/// room clock; tests advance a fake.
pub trait StaleClock: Clone + Send + Sync + std::fmt::Debug {
    /// Current time in unix millis.
    fn now_ms(&self) -> u64;
}

/// Production [`StaleClock`]: the room-state clock.
#[derive(Clone, Debug, Default)]
pub struct SystemStaleClock;

impl StaleClock for SystemStaleClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(now_ms()).unwrap_or(0)
    }
}

/// Injectable resolver behind the refresh. Production runs the T19 pipeline
/// through [`run_resolver`]; tests count calls and return a fresh URL.
pub trait StaleResolve: Clone + Send + Sync + std::fmt::Debug {
    /// Re-resolve `url` (`name` is the item title hint), like a playlist add.
    fn resolve(
        &self,
        url: String,
        name: Option<String>,
    ) -> impl Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send;
}

/// Production [`StaleResolve`]: the same resolver the playlist add path uses.
#[derive(Clone, Debug)]
pub struct LiveStaleResolve {
    serve: WsConfig,
    allow: AllowList,
}

impl StaleResolve for LiveStaleResolve {
    async fn resolve(
        &self,
        url: String,
        name: Option<String>,
    ) -> Result<ResolvedMedia, ResolveFailure> {
        Box::pin(run_resolver(
            &self.serve,
            &self.allow,
            &url,
            name.as_deref(),
        ))
        .await
    }
}

/// Wiring for [`StaleRefresh::new`]: keeps the constructor under the
/// argument-count lint (same reason [`MintTarget`] exists).
#[derive(Clone, Debug)]
pub struct StaleRefreshTarget<R, T, D, V, C> {
    /// Room-state backend (load + save).
    pub rooms: R,
    /// Proxy-token backend (mint).
    pub tokens: T,
    /// DNS for the SSRF re-resolve check.
    pub dns: D,
    /// In-process fan-out for the refreshed `room:snapshot`.
    pub fanout: Fanout,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemptions for the SSRF gate.
    pub allow: AllowList,
    /// Server default for the snapshot's `youtubeIframe` field.
    pub youtube_iframe_default: bool,
    /// Room playlist cap (for the action-log context).
    pub playlist_limit: u32,
    /// Room action-log cap (for the action-log context).
    pub action_log_limit: u32,
    /// Cooldown clock.
    pub clock: C,
    /// Item re-resolver.
    pub resolve: V,
}

/// Real [`StaleRefreshHook`]: re-resolves expired items in the background.
///
/// Type parameters mirror the seams the refresh touches: `R` loads/saves
/// rooms, `T` mints proxy tokens, `D` gates the mint, `V` re-resolves, `C`
/// times the cooldown. Production is
/// `StaleRefresh<Store, Store, SystemDns, LiveStaleResolve, SystemStaleClock>`
/// (see [`StaleRefresh::live`]); tests inject fakes.
#[derive(Clone, Debug)]
pub struct StaleRefresh<R, T, D, V, C> {
    target: StaleRefreshTarget<R, T, D, V, C>,
    last_refresh_ms: Arc<Mutex<HashMap<(String, String), u64>>>,
}

impl<R, T, D, V, C> StaleRefresh<R, T, D, V, C> {
    /// Build the hook from its [`StaleRefreshTarget`] wiring.
    #[must_use]
    pub fn new(target: StaleRefreshTarget<R, T, D, V, C>) -> Self {
        Self {
            target,
            last_refresh_ms: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl
    StaleRefresh<
        bakawatch_store::store::LiveRooms,
        bakawatch_store::store::Tokens,
        bakawatch_media::url_safety::dns::SystemDns,
        LiveStaleResolve,
        SystemStaleClock,
    >
{
    /// Production hook: Valkey rooms + tokens, system DNS, the T19 resolver,
    /// and the room clock, fanning refreshed snapshots out on `fanout`.
    #[must_use]
    pub fn live(store: &Store, fanout: &Fanout, serve: &WsConfig) -> Self {
        Self::new(StaleRefreshTarget {
            rooms: store.live.clone(),
            tokens: store.tokens.clone(),
            dns: bakawatch_media::url_safety::dns::SystemDns,
            fanout: fanout.clone(),
            allow: allowlist(serve),
            youtube_iframe_default: serve.youtube_iframe_default,
            playlist_limit: serve.room_playlist_limit,
            action_log_limit: serve.room_action_log_limit,
            clock: SystemStaleClock,
            resolve: LiveStaleResolve {
                serve: serve.clone(),
                allow: allowlist(serve),
            },
        })
    }
}

impl<R, T, D, V, C> StaleRefreshHook for StaleRefresh<R, T, D, V, C>
where
    R: ReclaimRoomStore + Clone + Send + Sync + 'static,
    T: TokenStore + Clone + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
    V: StaleResolve + Clone + 'static,
    C: StaleClock + Clone + 'static,
{
    async fn on_stale_upstream(&self, payload: &ProxyPayload) {
        let (Some(room_id), Some(item_id)) = (payload.room_id.clone(), payload.media_id.clone())
        else {
            tracing::debug!("stale proxy payload without room/item ids: no refresh");
            return;
        };
        let now = self.target.clock.now_ms();
        {
            let mut tracked = self
                .last_refresh_ms
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if tracked
                .get(&(room_id.clone(), item_id.clone()))
                .is_some_and(|prev| now.saturating_sub(*prev) < STALE_REFRESH_COOLDOWN_MS)
            {
                tracing::debug!(
                    room = %room_id,
                    item = %item_id,
                    "stale proxy payload within cooldown: no refresh"
                );
                return;
            }
            if tracked.len() >= STALE_REFRESH_TRACKED_MAX {
                tracked.retain(|_, at| now.saturating_sub(*at) < STALE_REFRESH_COOLDOWN_MS);
                if tracked.len() >= STALE_REFRESH_TRACKED_MAX
                    && let Some(oldest) = tracked.keys().next().cloned()
                {
                    tracked.remove(&oldest);
                }
            }
            tracked.insert((room_id.clone(), item_id.clone()), now);
        }
        // Spawned: the 409 returns while the resolver runs.
        let this = self.clone();
        tokio::spawn(async move {
            this.refresh(room_id, item_id).await;
        });
    }
}

impl<R, T, D, V, C> StaleRefresh<R, T, D, V, C>
where
    R: ReclaimRoomStore + Send + Sync,
    T: TokenStore + Send + Sync,
    D: DnsLookup + Send + Sync,
    V: StaleResolve,
    C: StaleClock,
{
    /// Re-resolve one item and fan out the refreshed snapshot. Failures
    /// (missing room/item, resolve or mint error, racing source-URL change)
    /// leave the item untouched and fan out nothing; the next stale response
    /// after the cooldown retries.
    async fn refresh(&self, room_id: String, item_id: String) {
        let target = &self.target;
        let state = match target.rooms.load_room(&room_id).await {
            Ok(Some(state)) => state,
            Ok(None) => {
                tracing::debug!(room = %room_id, "stale refresh: room gone");
                return;
            }
            Err(err) => {
                tracing::warn!(room = %room_id, %err, "stale refresh: room load failed");
                return;
            }
        };
        let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
            tracing::debug!(room = %room_id, item = %item_id, "stale refresh: item gone");
            return;
        };
        if item.source_url.trim().is_empty() {
            tracing::debug!(room = %room_id, item = %item_id, "stale refresh: no source URL");
            return;
        }
        let url = item.source_url.clone();
        let name = (!item.name.trim().is_empty()).then(|| item.name.clone());
        let media = match target.resolve.resolve(url.clone(), name).await {
            Ok(media) => media,
            Err(err) => {
                tracing::warn!(room = %room_id, item = %item_id, %err, "stale refresh: re-resolve failed");
                return;
            }
        };
        // Re-load after the (slow) resolve: a racing edit that changed the
        // source URL wins, and the fresh resolve is dropped.
        let mut state: RoomState = match target.rooms.load_room(&room_id).await {
            Ok(Some(state)) => state,
            Ok(None) => {
                tracing::debug!(room = %room_id, "stale refresh: room gone during resolve");
                return;
            }
            Err(err) => {
                tracing::warn!(room = %room_id, %err, "stale refresh: room reload failed");
                return;
            }
        };
        let now_ms = target.clock.now_ms();
        let mint_target = MintTarget {
            room_id: room_id.clone(),
            item_id: item_id.clone(),
            allow: &target.allow,
            now_ms,
        };
        let playable = match mint_playable_url(&target.tokens, &target.dns, &media, &mint_target)
            .await
        {
            Ok(playable) => playable,
            Err(err) => {
                tracing::warn!(room = %room_id, item = %item_id, error = %err, "stale refresh: mint failed");
                return;
            }
        };
        let Some(item) = state.playlist.iter_mut().find(|item| item.id == item_id) else {
            tracing::debug!(room = %room_id, item = %item_id, "stale refresh: item gone during resolve");
            return;
        };
        if item.source_url != url {
            tracing::debug!(room = %room_id, item = %item_id, "stale refresh: source changed during resolve");
            return;
        }
        item.playable_url = playable;
        let ctx = PlaylistCtx {
            actor_id: None,
            now_ms: i64::try_from(now_ms).unwrap_or(i64::MAX),
            playlist_limit: target.playlist_limit,
            action_log_limit: target.action_log_limit,
        };
        touch(
            &mut state,
            &ctx,
            "playlist.refresh",
            json!({"itemId": item_id}),
        );
        if let Err(err) = target.rooms.save_room(&state).await {
            tracing::warn!(room = %room_id, item = %item_id, %err, "stale refresh: room save failed");
            return;
        }
        tracing::info!(room = %room_id, item = %item_id, "stale refresh: playable URL refreshed");
        target.fanout.publish(FanoutEvent::room(
            &room_id,
            build_snapshot_value(&state, target.youtube_iframe_default),
        ));
    }
}

#[cfg(test)]
mod tests;
