use crate::dispatch::snapshot::build_snapshot_message;
use crate::playlist::cmd::{
    PlaylistCmdError, PlaylistCtx, apply_refresh_started, apply_resolve_error, apply_resolved,
};
use crate::resolve::mint::{MintTarget, mint_resolved};
use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_egress::guard::DnsLookup;
use bakawatch_media::model::ResolvedMedia;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::repos::live::RoomStoreError;
use bakawatch_store::repos::tokens::{ProxyPayload, StaleRefreshHook};
use tracing::Instrument;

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
            tracing::warn!("stale proxy payload without room/item ids: no refresh");
            return;
        };
        let now = self.target.clock.now_ms();
        if self.in_cooldown(&room_id, &item_id, now) {
            return;
        }
        self.spawn_refresh(room_id, item_id);
    }
}

impl<D, V, C> StaleRefresh<D, V, C>
where
    D: DnsLookup + Clone + Send + Sync + 'static,
    V: StaleResolve + Clone + 'static,
    C: StaleClock + Clone + 'static,
{
    /// Run [`Self::refresh`] in the background, under its own span so the
    /// refresh is its own trace, searchable by `room` and `item`. The 409 does
    /// not wait for it.
    fn spawn_refresh(&self, room_id: String, item_id: String) {
        let span = tracing::info_span!("stale_refresh", room = %room_id, item = %item_id);
        tracing::info!(parent: &span, "stale refresh: queued");
        let this = self.clone();
        tokio::spawn(
            async move {
                this.refresh(room_id, item_id).await;
            }
            .instrument(span),
        );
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
        // The room shows `refreshing` until the commit or a failure replaces it.
        if !self.mark_refreshing(&room_id, &item_id, &source).await {
            return;
        }
        let media = match self.resolve_source(&room_id, &item_id, &source).await {
            Ok(media) => media,
            Err(reason) => {
                self.mark_failed(&room_id, &item_id, &reason).await;
                return;
            }
        };
        let now_ms = self.target.clock.now_ms();
        // Every upstream URL of the fresh resolve is minted (playable, streams,
        // caption and audio tracks, thumbnail), so no stale token survives the
        // refresh.
        let minted = match self.mint_media(&room_id, &item_id, media, now_ms).await {
            Ok(minted) => minted,
            Err(reason) => {
                self.mark_failed(&room_id, &item_id, &reason).await;
                return;
            }
        };
        let Some(state) = self
            .commit(&room_id, &item_id, &source, &minted, now_ms)
            .await
        else {
            return;
        };
        tracing::info!(room = %room_id, item = %item_id, "stale refresh: playable URL refreshed");
        self.publish_snapshot(&room_id, &state);
    }

    /// Mark the item `refreshing` and publish it. False when the item is gone
    /// or its source changed, so there is nothing to refresh.
    async fn mark_refreshing(&self, room_id: &str, item_id: &str, source: &SourceTarget) -> bool {
        let result = room_state_update(&self.target.store, room_id, |state: &mut RoomState| {
            let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
                return Err(CommitRefusal::Gone);
            };
            if item.source_url != source.url {
                return Err(CommitRefusal::SourceChanged);
            }
            apply_refresh_started(state, item_id).map_err(CommitRefusal::Apply)
        })
        .await;
        match result {
            Ok((saved, ())) => {
                self.publish_snapshot(room_id, &saved);
                true
            }
            Err(RoomStateUpdateError::Mutate(CommitRefusal::Apply(err))) => {
                apply_failed(room_id, item_id, &err);
                false
            }
            Err(RoomStateUpdateError::Mutate(_)) => {
                item_event(
                    room_id,
                    item_id,
                    "stale refresh: item changed before refresh",
                );
                false
            }
            Err(RoomStateUpdateError::NotFound) => {
                room_gone(room_id, "stale refresh: room gone before refresh");
                false
            }
            Err(err) => {
                save_failed(room_id, item_id, &err);
                false
            }
        }
    }

    /// Mark the item `error` with `reason`, so the room shows why its link
    /// could not be refreshed. The last URL stays until a refresh replaces it.
    async fn mark_failed(&self, room_id: &str, item_id: &str, reason: &str) {
        let ctx = PlaylistCtx {
            actor_id: None,
            now_ms: i64::try_from(self.target.clock.now_ms()).unwrap_or(i64::MAX),
            playlist_limit: self.target.playlist_limit,
            action_log_limit: self.target.action_log_limit,
        };
        let result = room_state_update(&self.target.store, room_id, |state: &mut RoomState| {
            apply_resolve_error(state, item_id, reason, &ctx)
        })
        .await;
        match result {
            Ok((saved, ())) => self.publish_snapshot(room_id, &saved),
            Err(err) => save_failed(room_id, item_id, &err),
        }
    }

    fn publish_snapshot(&self, room_id: &str, state: &RoomState) {
        self.target.fanout.publish(FanoutEvent::room(
            room_id,
            build_snapshot_message(state, self.target.youtube_iframe_default),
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

    /// Re-resolve the item's source URL; the error text is the reason shown in the room.
    async fn resolve_source(
        &self,
        room_id: &str,
        item_id: &str,
        source: &SourceTarget,
    ) -> Result<ResolvedMedia, String> {
        match self
            .target
            .resolve
            .resolve(source.url.clone(), source.name.clone())
            .await
        {
            Ok(media) => Ok(media),
            Err(err) => {
                tracing::warn!(room = %room_id, item = %item_id, %err, "stale refresh: re-resolve failed");
                Err(format!("link refresh failed: {err}"))
            }
        }
    }

    /// Mint every URL of the fresh resolve; the error text is the reason shown in the room.
    async fn mint_media(
        &self,
        room_id: &str,
        item_id: &str,
        media: ResolvedMedia,
        now_ms: u64,
    ) -> Result<ResolvedMedia, String> {
        let target = &self.target;
        let mint_target = MintTarget {
            room_id: room_id.to_owned(),
            item_id: item_id.to_owned(),
            allow: &target.allow,
            now_ms,
        };
        match mint_resolved(&target.store, &target.dns, media, &mint_target).await {
            Ok(minted) => Ok(minted),
            Err(err) => {
                tracing::warn!(room = %room_id, item = %item_id, error = %err, "stale refresh: mint failed");
                Err(format!("link refresh failed: {err}"))
            }
        }
    }

    /// Apply the fresh resolve to the room under the CAS and return the
    /// stored room. The record is re-read at write time, so a racing edit
    /// that changed the source URL is seen and the fresh resolve is dropped.
    async fn commit(
        &self,
        room_id: &str,
        item_id: &str,
        source: &SourceTarget,
        minted: &ResolvedMedia,
        now_ms: u64,
    ) -> Option<RoomState> {
        let target = &self.target;
        let ctx = PlaylistCtx {
            actor_id: None,
            now_ms: i64::try_from(now_ms).unwrap_or(i64::MAX),
            playlist_limit: target.playlist_limit,
            action_log_limit: target.action_log_limit,
        };
        let result = room_state_update(&target.store, room_id, |state: &mut RoomState| {
            let Some(item) = state.playlist.iter().find(|item| item.id == item_id) else {
                return Err(CommitRefusal::Gone);
            };
            if item.source_url != source.url {
                return Err(CommitRefusal::SourceChanged);
            }
            apply_resolved(state, item_id, minted, &ctx).map_err(CommitRefusal::Apply)
        })
        .await;
        match result {
            Ok((saved, ())) => Some(saved),
            Err(RoomStateUpdateError::Mutate(CommitRefusal::Gone)) => {
                item_event(room_id, item_id, "stale refresh: item gone during resolve");
                None
            }
            Err(RoomStateUpdateError::Mutate(CommitRefusal::SourceChanged)) => {
                item_event(
                    room_id,
                    item_id,
                    "stale refresh: source changed during resolve",
                );
                None
            }
            Err(RoomStateUpdateError::Mutate(CommitRefusal::Apply(err))) => {
                apply_failed(room_id, item_id, &err);
                self.mark_failed(room_id, item_id, "link refresh: the new link was refused")
                    .await;
                None
            }
            Err(RoomStateUpdateError::NotFound) => {
                room_gone(room_id, "stale refresh: room gone during resolve");
                None
            }
            Err(err) => {
                save_failed(room_id, item_id, &err);
                None
            }
        }
    }
}

/// Why a refresh's fenced write refused to apply the fresh resolve.
enum CommitRefusal {
    /// The item left the playlist during the resolve.
    Gone,
    /// The item's source URL changed during the resolve.
    SourceChanged,
    /// `apply_resolved` refused the item.
    Apply(PlaylistCmdError),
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
    tracing::warn!(room = %room_id, "{}", message);
    None
}

/// Log a failed room load and yield `None`.
fn load_failed(room_id: &str, err: &RoomStoreError, message: &'static str) -> Option<RoomState> {
    tracing::warn!(room = %room_id, %err, "{}", message);
    None
}

/// Log a playlist-item event of the refresh (gone, changed, no source URL).
fn item_event(room_id: &str, item_id: &str, message: &'static str) {
    tracing::info!(room = %room_id, item = %item_id, "{}", message);
}

/// Log a refused `apply_resolved`.
fn apply_failed(room_id: &str, item_id: &str, err: &PlaylistCmdError) {
    tracing::warn!(room = %room_id, item = %item_id, error = ?err, "stale refresh: apply failed");
}

/// Log a failed save of the refreshed state.
fn save_failed(room_id: &str, item_id: &str, err: &impl std::fmt::Display) {
    tracing::warn!(room = %room_id, item = %item_id, %err, "stale refresh: room save failed");
}
