use crate::config::WsConfig;
use crate::dispatch::snapshot::build_snapshot_message;
use crate::hub::RoomHub;
use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx};
use crate::resolve::live;
use crate::resolve::mint::MintTarget;
use crate::resolve::prepared::{apply_prepared, prepare_outcome};
use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::Store;

use super::PlaylistRestError;

/// Fan out the `room:snapshot` of a stored room to the room's sockets: the
/// same fan-out the WS path emits.
pub fn fan_out_snapshot(hub: Option<&RoomHub>, youtube_iframe_default: bool, state: &RoomState) {
    if let Some(hub) = hub {
        hub.fanout().publish(FanoutEvent::room(
            &state.room_id,
            build_snapshot_message(state, youtube_iframe_default),
        ));
    }
}

/// Apply `mutate` to the room under the CAS, then fan out the stored
/// snapshot. The record is re-read at write time, so a concurrent WS write
/// is kept and retried on, never overwritten.
pub async fn update_and_fanout<T, E>(
    store: &Store,
    hub: Option<&RoomHub>,
    room_id: &str,
    youtube_iframe_default: bool,
    mutate: impl FnMut(&mut RoomState) -> Result<T, E>,
) -> Result<(RoomState, T), RoomStateUpdateError<E>> {
    let (saved, out) = room_state_update(store, room_id, mutate).await?;
    fan_out_snapshot(hub, youtube_iframe_default, &saved);
    Ok((saved, out))
}

/// Run the resolver follow-up for an add/retry item the sync op left
/// `resolving`: resolve, then apply the outcome to the room under the CAS
/// and fan out. Returns the stored room, or `None` when there was nothing
/// to resolve (no source URL: local files wait for `local-media:ready`).
/// The resolve runs with no room snapshot held; the mint runs before the
/// write.
#[allow(
    clippy::too_many_arguments,
    reason = "resolve finisher takes each side effect as its own input"
)]
pub async fn finish_resolve(
    store: &Store,
    hub: Option<&RoomHub>,
    serve: &WsConfig,
    room_id: &str,
    actor_id: &str,
    item_id: &str,
    url: &str,
    name: Option<&str>,
) -> Result<Option<RoomState>, PlaylistRestError> {
    if url.trim().is_empty() {
        return Ok(None);
    }
    let allow = AllowList::from(serve);
    let outcome = Box::pin(live::run_resolver(store, serve, &allow, url, name)).await;
    let now = now_ms();
    // Same mint-then-apply step as the WebSocket and first-play paths: relay
    // plans get same-origin proxy URLs before the item is stored.
    let target = MintTarget {
        room_id: room_id.to_owned(),
        item_id: item_id.to_owned(),
        allow: &allow,
        now_ms: u64::try_from(now).unwrap_or(0),
    };
    let prepared = prepare_outcome(store, &SystemDns, outcome, &target).await;
    let (saved, ()) = update_and_fanout(
        store,
        hub,
        room_id,
        serve.youtube_iframe_default,
        |state: &mut RoomState| {
            let ctx = PlaylistCtx {
                actor_id: Some(actor_id),
                now_ms: now,
                playlist_limit: serve.room_playlist_limit,
                action_log_limit: serve.room_action_log_limit,
            };
            apply_prepared(state, item_id, &prepared, &ctx)
        },
    )
    .await
    .map_err(|error| PlaylistRestError::from(&error))?;
    Ok(Some(saved))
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
) -> Result<bakawatch_schema::shared::playlist::PreviewRecord, PlaylistRestError> {
    let record = store
        .live
        .preview_record(preview_id)
        .await
        .map_err(|_| PlaylistRestError::Internal)?
        .ok_or(PlaylistRestError::PreviewNotFound)?;
    if crate::playlist::import::authorize_import(&record, room_id, caller_id).is_err() {
        return Err(PlaylistRestError::Unauthorized(
            "preview belongs to another room or caller",
        ));
    }
    Ok(record)
}

impl<E> From<&RoomStateUpdateError<E>> for PlaylistRestError {
    /// Map a failed fenced write to the REST error: a vanished room is 404,
    /// everything else (CAS exhaustion, store failure, a refused op) is 500.
    fn from(error: &RoomStateUpdateError<E>) -> Self {
        match error {
            RoomStateUpdateError::NotFound => PlaylistRestError::RoomNotFound,
            _ => PlaylistRestError::Internal,
        }
    }
}

impl From<RoomStateUpdateError<PlaylistCmdError>> for PlaylistRestError {
    /// Map a refused op on the mutation path: the op's own error keeps its
    /// status, a failed write maps through the `&RoomStateUpdateError` impl.
    fn from(error: RoomStateUpdateError<PlaylistCmdError>) -> Self {
        match error {
            RoomStateUpdateError::Mutate(refused) => PlaylistRestError::from(&refused),
            other => PlaylistRestError::from(&other),
        }
    }
}
