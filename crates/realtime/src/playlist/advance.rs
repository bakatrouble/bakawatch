//! Queue advance (`playlist:advance`): the only way the
//! playing item changes besides removing it.
//!
//! The playlist is a queue: clicking a row never switches the playing item
//! (`playlist:select` is rejected at the wire). Only skip and end-of-media
//! advance it, through one command with `{itemId, reason}` (`skip` or
//! `ended`). The advance applies only when `itemId` is the current item's
//! id, so duplicates and stale end-of-media reports are no-ops, never
//! errors. When a next item exists the current item is removed, the next
//! item becomes current from 0, and the room unpauses so it plays. The last
//! item is never removed by advance (skip is disabled there in the UI).

use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx, reset_timeline, touch};
use bakawatch_schema::room::action_detail::{ActionLogDetail, PlaylistAdvanceDetail};
use bakawatch_schema::room::rules::playback::projected_ms;
use bakawatch_schema::room::{PlaylistItem, RoomState};
use bakawatch_schema::shared::AdvanceReason;

pub const ADVANCE_MESSAGE_TYPE: &str = "playlist:advance";

/// How close to the known duration the server projection must be for an
/// `ended` report to count: 1.5 s covers end-of-media detection
/// drift between the reporter's player and the server clock.
pub const ENDED_TOLERANCE_MS: i64 = 1_500;

/// What [`advance`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvanceOutcome {
    /// The current item was removed; the next item is current at `index`.
    Advanced { index: usize },
    /// Stale or duplicate `itemId`, the last item, or an empty playlist:
    /// the state is untouched (no revision bump, no log entry).
    Noop,
}

// Advance the queue past its current item. Stale or duplicate `itemId`s and
// the last item are no-ops (state untouched), checked before permission so
// a repeated end-of-media report never errors. Otherwise permission is
// enforced here, identically for both backends: `skip` needs the mutation
// permission; `ended` needs the room's own projection
// ([`projected_ms`](bakawatch_schema::room::rules::playback::projected_ms), already capped at the
// item's known duration) to have reached that duration minus
// [`ENDED_TOLERANCE_MS`]. An `ended` report for an item whose duration is
// unknown on the server is only accepted from a member with the mutation
// permission — a guest must never advance the queue on its word alone.
// Rejections are [`PlaylistCmdError::Unauthorized`] (`room:error`
// / `unauthorized`) and change nothing.
//
/// @channel /api/ws
/// Advance the queue past the current item.
/// `skip` needs the mutation permission; `ended` needs the server's projection
/// to have reached the item's known duration (or the mutation permission when
/// the duration is unknown). A stale or duplicate item id, and the last item,
/// are no-ops; the last item is never removed.
/// @tag playlist
/// @send PlaylistAdvance: $PlaylistAdvanceMessage
/// @openapi message PlaylistAdvance
/// name: playlist:advance
#[allow(
    clippy::cast_precision_loss,
    reason = "item durations are ms-scale; exact in f64."
)]
pub fn advance(
    state: &mut RoomState,
    item_id: &str,
    reason: AdvanceReason,
    ctx: &PlaylistCtx<'_>,
    can_mutate: bool,
) -> Result<AdvanceOutcome, PlaylistCmdError> {
    let current_id = state.playlist.first().map(|item| item.id.clone());
    if current_id.as_deref() != Some(item_id) {
        return Ok(AdvanceOutcome::Noop);
    }
    // The last item is never removed by advance (skip is disabled there).
    if state.playlist.len() < 2 {
        return Ok(AdvanceOutcome::Noop);
    }
    match reason {
        AdvanceReason::Skip => {
            if !can_mutate {
                return Err(PlaylistCmdError::Unauthorized);
            }
        }
        AdvanceReason::Ended => match state
            .playlist
            .first()
            .and_then(PlaylistItem::known_duration_ms)
        {
            Some(duration_ms) => {
                if projected_ms(state, ctx.now_ms) < (duration_ms - ENDED_TOLERANCE_MS) as f64 {
                    return Err(PlaylistCmdError::Unauthorized);
                }
            }
            None => {
                if !can_mutate {
                    return Err(PlaylistCmdError::Unauthorized);
                }
            }
        },
    }
    let removed = state.playlist.remove(0);
    state.playback.paused = false;
    reset_timeline(state, ctx.now_ms);
    touch(
        state,
        ctx,
        ActionLogDetail::PlaylistAdvance(PlaylistAdvanceDetail {
            item_id: removed.id,
            reason,
        }),
    );
    Ok(AdvanceOutcome::Advanced { index: 0 })
}
