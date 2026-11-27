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

pub mod refresh;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use crate::config::WsConfig;
use crate::hub::fanout::Fanout;
use crate::resolve::live::run_resolver_uncached;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_store::Store;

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

/// Injectable resolver behind the refresh. Production runs the pipeline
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
    store: Store,
}

impl StaleResolve for LiveStaleResolve {
    async fn resolve(
        &self,
        url: String,
        name: Option<String>,
    ) -> Result<ResolvedMedia, ResolveFailure> {
        Box::pin(run_resolver_uncached(
            &self.store,
            &self.serve,
            &self.allow,
            &url,
            name.as_deref(),
        ))
        .await
    }
}

/// Wiring for [`StaleRefresh::new`]: keeps the constructor under the
/// argument-count lint (same reason
/// [`MintTarget`](crate::resolve::mint::MintTarget) exists).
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
    /// Production hook: Valkey rooms + tokens, system DNS, the resolver,
    /// and the room clock, fanning refreshed snapshots out on `fanout`.
    #[must_use]
    pub fn live(store: &Store, fanout: &Fanout, serve: &WsConfig) -> Self {
        Self::new(StaleRefreshTarget {
            store: store.clone(),
            dns: bakawatch_egress::dns::SystemDns,
            fanout: fanout.clone(),
            allow: AllowList::from(serve),
            youtube_iframe_default: serve.youtube_iframe_default,
            playlist_limit: serve.room_playlist_limit,
            action_log_limit: serve.room_action_log_limit,
            clock: SystemStaleClock,
            resolve: LiveStaleResolve {
                serve: serve.clone(),
                allow: AllowList::from(serve),
                store: store.clone(),
            },
        })
    }
}
