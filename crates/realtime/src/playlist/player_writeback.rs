//! Player write-backs: the item error, duration and title a viewer's player
//! reports for the current queue item (SYNC-246 split of [`crate::playlist::cmd`]).

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, PlaylistItemDurationDetail, PlaylistItemErrorDetail, PlaylistItemTitleDetail,
};

use super::cmd::{PlaylistCmdError, PlaylistCtx, find, touch, touch_resolver};

// Player write-back: record a playback error message for an item.
//
/// @channel /api/ws
/// Report an item error.
/// Marks the item failed so it can be retried or skipped.
/// @tag playlist
/// @send PlaylistItemError: $PlaylistItemErrorMessage
/// @openapi message PlaylistItemError
/// name: playlist:item:error
pub fn item_error(
    state: &mut RoomState,
    item_id: &str,
    message: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    let item = find(state, item_id)?;
    "error".clone_into(&mut item.ingest_status);
    item.ingest_error = Some(message.to_owned());
    touch_resolver(
        state,
        ctx,
        ActionLogDetail::PlaylistItemError(PlaylistItemErrorDetail {
            item_id: item_id.to_owned(),
            error: message.to_owned(),
        }),
    );
    Ok(())
}

// Player write-back: record duration seconds for an item.
//
/// @channel /api/ws
/// Stamp an item's duration.
/// Known durations keep seeks and the progress bar exact.
/// @tag playlist
/// @send PlaylistItemDuration: $PlaylistItemDurationMessage
/// @openapi message PlaylistItemDuration
/// name: playlist:item:duration
pub fn item_duration(
    state: &mut RoomState,
    item_id: &str,
    secs: f64,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    if !secs.is_finite() || secs < 0.0 {
        return Err(PlaylistCmdError::BadPayload);
    }
    find(state, item_id)?.duration_seconds = Some(secs);
    touch(
        state,
        ctx,
        ActionLogDetail::PlaylistItemDuration(PlaylistItemDurationDetail {
            item_id: item_id.to_owned(),
            duration_seconds: secs,
        }),
    );
    Ok(())
}

// Player write-back: set an item's title.
//
/// @channel /api/ws
/// Stamp an item's title.
/// Display names from the player override the probed fallback.
/// @tag playlist
/// @send PlaylistItemTitle: $PlaylistItemTitleMessage
/// @openapi message PlaylistItemTitle
/// name: playlist:item:title
pub fn item_title(
    state: &mut RoomState,
    item_id: &str,
    title: &str,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    title.clone_into(&mut find(state, item_id)?.name);
    touch(
        state,
        ctx,
        ActionLogDetail::PlaylistItemTitle(PlaylistItemTitleDetail {
            item_id: item_id.to_owned(),
            title: title.to_owned(),
        }),
    );
    Ok(())
}
