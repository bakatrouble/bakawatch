use crate::config::WsConfig;
use crate::dispatch::snapshot::build_snapshot_value;
use crate::hub::RoomHub;
use crate::playlist::cmd::{PlaylistCtx, apply_resolve_error};
use crate::resolve::live;
use crate::resolve::mint::{MintTarget, finalize_resolve};
use crate::room::state::now_ms;
use bakawatch_egress::dns::SystemDns;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::Store;

use super::PlaylistRestError;

/// Persist `state` (500 on failure) and fan out its `room:snapshot` to the
/// room's sockets — the same fan-out the WS path emits.
pub async fn save_and_fanout(
    store: &Store,
    hub: Option<&RoomHub>,
    youtube_iframe_default: bool,
    state: &RoomState,
) -> Result<(), PlaylistRestError> {
    store
        .live
        .put_state(state)
        .await
        .map_err(|_| PlaylistRestError::Internal)?;
    if let Some(hub) = hub {
        hub.fanout().publish(FanoutEvent::room(
            &state.room_id,
            build_snapshot_value(state, youtube_iframe_default),
        ));
    }
    Ok(())
}

/// Run the resolver follow-up for an add/retry item the sync op left
/// `resolving`: resolve, apply the outcome to `state`, persist, and fan out.
/// A backend without a resolver (tests) leaves the item `resolving`. A retry
/// on an item with no source URL (local files) skips the run: the item stays
/// `resolving` until the provider publishes `local-media:ready`.
#[allow(
    clippy::too_many_arguments,
    reason = "resolve finisher takes each side effect as its own input"
)]
pub async fn finish_resolve(
    store: &Store,
    hub: Option<&RoomHub>,
    serve: &WsConfig,
    state: &mut RoomState,
    actor_id: &str,
    item_id: &str,
    url: &str,
    name: Option<&str>,
) -> Result<(), PlaylistRestError> {
    if url.trim().is_empty() {
        return Ok(());
    }
    let allow = live::allowlist(serve);
    let outcome = Box::pin(live::run_resolver(serve, &allow, url, name)).await;
    let now = now_ms();
    let ctx = PlaylistCtx {
        actor_id: Some(actor_id),
        now_ms: now,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    // Same mint-then-apply step as the WebSocket and first-play paths: relay
    // plans get same-origin proxy URLs before the item is stored.
    let target = MintTarget {
        room_id: state.room_id.clone(),
        item_id: item_id.to_owned(),
        allow: &allow,
        now_ms: u64::try_from(now).unwrap_or(0),
    };
    match outcome {
        Ok(media) => finalize_resolve(state, store, &SystemDns, Ok(media), &ctx, &target)
            .await
            .map_err(|_| PlaylistRestError::Internal)?,
        Err(failure) => apply_resolve_error(state, item_id, &failure.to_string(), &ctx)
            .map_err(|_| PlaylistRestError::Internal)?,
    }
    save_and_fanout(store, hub, serve.youtube_iframe_default, state).await
}

/// Load the preview an import names, checked against the room and caller it
/// was taken for.
///
/// # Errors
/// [`PlaylistRestError::PreviewNotFound`] when no such preview exists,
/// [`PlaylistRestError::Unauthorized`] when it belongs to another room or
/// caller, and [`PlaylistRestError::Internal`] on a store failure.
pub async fn load_import_preview(
    store: &Store,
    preview_id: &str,
    room_id: &str,
    caller_id: &str,
) -> Result<crate::playlist::preview::PreviewRecord, PlaylistRestError> {
    let raw = store
        .live
        .preview_json(preview_id)
        .await
        .map_err(|_| PlaylistRestError::Internal)?;
    let record = match raw {
        Some(json) => serde_json::from_str(&json).map_err(|_| PlaylistRestError::Internal)?,
        None => return Err(PlaylistRestError::PreviewNotFound),
    };
    if crate::playlist::import::authorize_import(&record, room_id, caller_id).is_err() {
        return Err(PlaylistRestError::Unauthorized(
            "preview belongs to another room or caller",
        ));
    }
    Ok(record)
}
