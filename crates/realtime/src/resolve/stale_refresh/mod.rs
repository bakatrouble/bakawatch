//! Stale upstream refresh for the media proxy.
//!
//! YouTube-style signed URLs die after a few hours, so a proxied item starts
//! answering upstream 401/403/404/410. The proxy handler answers that first request
//! with 409 `upstream_expired` and fires
//! [`StaleRefreshHook`](bakawatch_media::proxy::StaleRefreshHook); this module is
//! the real hook. On a 401/403/404/410 for a payload carrying `room_id` and
//! `media_id`, it re-resolves the item's `source_url` with
//! [`run_resolver_uncached`](crate::resolve::live::run_resolver_uncached), so
//! the yt-dlp video cache cannot return the same expired URLs again. It mints
//! the whole result through [`mint_resolved`](crate::resolve::mint::mint_resolved)
//! and applies it with [`apply_resolved`](crate::playlist::cmd::apply_resolved)
//! (playable URL, streams, caption and audio tracks, thumbnail), then fans out
//! `room:snapshot` so viewers pick up the new URLs. The first 409 stands, so
//! the client retries against the new source.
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

use crate::config::WsConfig;
use crate::dispatch::snapshot::build_snapshot_value;
use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx, apply_resolved};
use crate::resolve::live::{allowlist, run_resolver_uncached};
use crate::resolve::mint::{MintTarget, mint_resolved};
use crate::room::state::now_ms;
use bakawatch_egress::guard::{AllowList, DnsLookup};
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::room_state::RoomStoreError;

use crate::hub::fanout::Fanout;
use bakawatch_store::Store;
use bakawatch_store::tokens::{ProxyPayload, StaleRefreshHook};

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
        Box::pin(run_resolver_uncached(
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
pub struct StaleRefreshTarget<D, V, C> {
    /// The store: room state (load + save) and proxy tokens (mint).
    pub store: Store,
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
/// Type parameters: `D` gates the mint, `V` re-resolves, `C` times the
/// cooldown. The store handle carries the room and token repos. Production is
/// `StaleRefresh<SystemDns, LiveStaleResolve, SystemStaleClock>` (see
/// [`StaleRefresh::live`]); tests inject fakes for the other parameters.
#[derive(Clone, Debug)]
pub struct StaleRefresh<D, V, C> {
    target: StaleRefreshTarget<D, V, C>,
    last_refresh_ms: Arc<Mutex<HashMap<(String, String), u64>>>,
}

impl<D, V, C> StaleRefresh<D, V, C> {
    /// Build the hook from its [`StaleRefreshTarget`] wiring.
    #[must_use]
    pub fn new(target: StaleRefreshTarget<D, V, C>) -> Self {
        Self {
            target,
            last_refresh_ms: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Check-and-record the per-item cooldown: `true` when the item refreshed
    /// inside [`STALE_REFRESH_COOLDOWN_MS`], `false` after recording `now`.
    fn in_cooldown(&self, room_id: &str, item_id: &str, now: u64) -> bool {
        let mut tracked = self
            .last_refresh_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (room_id.to_owned(), item_id.to_owned());
        if tracked
            .get(&key)
            .is_some_and(|prev| now.saturating_sub(*prev) < STALE_REFRESH_COOLDOWN_MS)
        {
            tracing::debug!(
                room = %room_id,
                item = %item_id,
                "stale proxy payload within cooldown: no refresh"
            );
            return true;
        }
        if tracked.len() >= STALE_REFRESH_TRACKED_MAX {
            tracked.retain(|_, at| now.saturating_sub(*at) < STALE_REFRESH_COOLDOWN_MS);
            if tracked.len() >= STALE_REFRESH_TRACKED_MAX
                && let Some(oldest) = tracked.keys().next().cloned()
            {
                tracked.remove(&oldest);
            }
        }
        tracked.insert(key, now);
        false
    }
}

impl StaleRefresh<bakawatch_egress::dns::SystemDns, LiveStaleResolve, SystemStaleClock> {
    /// Production hook: Valkey rooms + tokens, system DNS, the T19 resolver,
    /// and the room clock, fanning refreshed snapshots out on `fanout`.
    #[must_use]
    pub fn live(store: &Store, fanout: &Fanout, serve: &WsConfig) -> Self {
        Self::new(StaleRefreshTarget {
            store: store.clone(),
            dns: bakawatch_egress::dns::SystemDns,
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

impl<D, V, C> StaleRefreshHook for StaleRefresh<D, V, C>
where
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
        if self.in_cooldown(&room_id, &item_id, now) {
            return;
        }
        // Spawned: the 409 returns while the resolver runs.
        let this = self.clone();
        tokio::spawn(async move {
            this.refresh(room_id, item_id).await;
        });
    }
}

impl<D, V, C> StaleRefresh<D, V, C>
where
    D: DnsLookup + Send + Sync,
    V: StaleResolve,
    C: StaleClock,
{
    /// Re-resolve one item and fan out the refreshed snapshot. Failures
    /// (missing room/item, resolve or mint error, racing source-URL change)
    /// leave the item untouched and fan out nothing; the next stale response
    /// after the cooldown retries.
    async fn refresh(&self, room_id: String, item_id: String) {
        let Some(state) = self.load_room(&room_id).await else {
            return;
        };
        let Some(source) = source_target(&state, &room_id, &item_id) else {
            return;
        };
        let Some(media) = self.resolve_source(&room_id, &item_id, &source).await else {
            return;
        };
        // Re-load after the (slow) resolve: a racing edit that changed the
        // source URL wins, and the fresh resolve is dropped.
        let Some(mut state) = self.reload_room(&room_id).await else {
            return;
        };
        let now_ms = self.target.clock.now_ms();
        // Every upstream URL of the fresh resolve is minted (playable, streams,
        // caption and audio tracks, thumbnail), so no stale token survives the
        // refresh.
        let Some(minted) = self.mint_media(&room_id, &item_id, media, now_ms).await else {
            return;
        };
        if !self
            .commit(&mut state, &room_id, &item_id, &source, &minted, now_ms)
            .await
        {
            return;
        }
        tracing::info!(room = %room_id, item = %item_id, "stale refresh: playable URL refreshed");
        self.target.fanout.publish(FanoutEvent::room(
            &room_id,
            build_snapshot_value(&state, self.target.youtube_iframe_default),
        ));
    }

    /// First room load; `None` when the room is gone or the load failed.
    async fn load_room(&self, room_id: &str) -> Option<RoomState> {
        match self.target.store.live.get_state(room_id).await {
            Ok(Some(state)) => Some(state),
            Ok(None) => room_gone(room_id, "stale refresh: room gone"),
            Err(err) => load_failed(room_id, &err, "stale refresh: room load failed"),
        }
    }

    /// Room reload after the resolve; `None` when gone or the load failed.
    async fn reload_room(&self, room_id: &str) -> Option<RoomState> {
        match self.target.store.live.get_state(room_id).await {
            Ok(Some(state)) => Some(state),
            Ok(None) => room_gone(room_id, "stale refresh: room gone during resolve"),
            Err(err) => load_failed(room_id, &err, "stale refresh: room reload failed"),
        }
    }

    /// Re-resolve the item's source URL; `None` when the resolve failed.
    async fn resolve_source(
        &self,
        room_id: &str,
        item_id: &str,
        source: &SourceTarget,
    ) -> Option<ResolvedMedia> {
        match self
            .target
            .resolve
            .resolve(source.url.clone(), source.name.clone())
            .await
        {
            Ok(media) => Some(media),
            Err(err) => {
                tracing::warn!(room = %room_id, item = %item_id, %err, "stale refresh: re-resolve failed");
                None
            }
        }
    }

    /// Mint every URL of the fresh resolve; `None` when the mint failed.
    async fn mint_media(
        &self,
        room_id: &str,
        item_id: &str,
        media: ResolvedMedia,
        now_ms: u64,
    ) -> Option<ResolvedMedia> {
        let target = &self.target;
        let mint_target = MintTarget {
            room_id: room_id.to_owned(),
            item_id: item_id.to_owned(),
            allow: &target.allow,
            now_ms,
        };
        match mint_resolved(&target.store, &target.dns, media, &mint_target).await {
            Ok(minted) => Some(minted),
            Err(err) => {
                tracing::warn!(room = %room_id, item = %item_id, error = %err, "stale refresh: mint failed");
                None
            }
        }
    }

    /// Apply the fresh resolve onto the reloaded state and persist it.
    async fn commit(
        &self,
        state: &mut RoomState,
        room_id: &str,
        item_id: &str,
        source: &SourceTarget,
        minted: &ResolvedMedia,
        now_ms: u64,
    ) -> bool {
        let target = &self.target;
        let Some(item) = state.playlist.iter_mut().find(|item| item.id == item_id) else {
            item_event(room_id, item_id, "stale refresh: item gone during resolve");
            return false;
        };
        if item.source_url != source.url {
            item_event(
                room_id,
                item_id,
                "stale refresh: source changed during resolve",
            );
            return false;
        }
        let ctx = PlaylistCtx {
            actor_id: None,
            now_ms: i64::try_from(now_ms).unwrap_or(i64::MAX),
            playlist_limit: target.playlist_limit,
            action_log_limit: target.action_log_limit,
        };
        if let Err(err) = apply_resolved(state, item_id, minted, &ctx) {
            apply_failed(room_id, item_id, &err);
            return false;
        }
        if let Err(err) = target.store.live.put_state(state).await {
            save_failed(room_id, item_id, &err);
            return false;
        }
        true
    }
}

/// The item's URL to re-resolve plus the title hint handed to the resolver.
struct SourceTarget {
    url: String,
    name: Option<String>,
}

/// Read the item's source target; `None` when it is gone or has no source URL.
fn source_target(state: &RoomState, room_id: &str, item_id: &str) -> Option<SourceTarget> {
    let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
        item_event(room_id, item_id, "stale refresh: item gone");
        return None;
    };
    if item.source_url.trim().is_empty() {
        item_event(room_id, item_id, "stale refresh: no source URL");
        return None;
    }
    Some(SourceTarget {
        url: item.source_url.clone(),
        name: (!item.name.trim().is_empty()).then(|| item.name.clone()),
    })
}

/// Log a room absent from the store and yield `None`.
fn room_gone(room_id: &str, message: &'static str) -> Option<RoomState> {
    tracing::debug!(room = %room_id, "{}", message);
    None
}

/// Log a failed room load and yield `None`.
fn load_failed(room_id: &str, err: &RoomStoreError, message: &'static str) -> Option<RoomState> {
    tracing::warn!(room = %room_id, %err, "{}", message);
    None
}

/// Log a playlist-item event of the refresh (gone, changed, no source URL).
fn item_event(room_id: &str, item_id: &str, message: &'static str) {
    tracing::debug!(room = %room_id, item = %item_id, "{}", message);
}

/// Log a refused `apply_resolved`.
fn apply_failed(room_id: &str, item_id: &str, err: &PlaylistCmdError) {
    tracing::warn!(room = %room_id, item = %item_id, error = ?err, "stale refresh: apply failed");
}

/// Log a failed save of the refreshed state.
fn save_failed(room_id: &str, item_id: &str, err: &RoomStoreError) {
    tracing::warn!(room = %room_id, item = %item_id, %err, "stale refresh: room save failed");
}

#[cfg(test)]
mod tests;
