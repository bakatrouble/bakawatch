use crate::dispatch::snapshot::build_snapshot_value;
use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx, apply_resolved};
use crate::resolve::mint::{MintTarget, mint_resolved};
use bakawatch_egress::guard::DnsLookup;
use bakawatch_media::model::ResolvedMedia;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::room_state::RoomStoreError;
use bakawatch_store::tokens::{ProxyPayload, StaleRefreshHook};

use super::{StaleClock, StaleRefresh, StaleResolve};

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
