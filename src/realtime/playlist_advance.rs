//! Queue advance (`playlist:advance`, SYNC-144/145/146): the only way the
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

use serde_json::{Value, json};

use super::playlist_cmd::{PlaylistCmdError, PlaylistCtx, reset_timeline, touch};
use super::state::RoomState;

pub const ADVANCE_MESSAGE_TYPE: &str = "playlist:advance";

/// Why the queue advances: the skip button (`skip`, mutators only) or a
/// viewer's end-of-media report (`ended`, any joined member).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvanceReason {
    Skip,
    Ended,
}

impl AdvanceReason {
    /// Parse the wire `reason`. Anything else is a bad payload.
    #[must_use]
    pub fn parse(reason: &str) -> Option<Self> {
        match reason {
            "skip" => Some(Self::Skip),
            "ended" => Some(Self::Ended),
            _ => None,
        }
    }

    /// Wire spelling, for the action log.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Ended => "ended",
        }
    }
}

/// What [`advance`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvanceOutcome {
    /// The current item was removed; the next item is current at `index`.
    Advanced { index: usize },
    /// Stale or duplicate `itemId`, the last item, or an empty playlist:
    /// the state is untouched (no revision bump, no log entry).
    Noop,
}

/// Advance the queue past its current item. Both reasons behave the same
/// here; permission (`skip` needs [`super::gate::can_mutate`], `ended` is
/// open to every role) is enforced by the transport before this runs.
pub fn advance(
    state: &mut RoomState,
    item_id: &str,
    reason: AdvanceReason,
    ctx: &PlaylistCtx<'_>,
) -> Result<AdvanceOutcome, PlaylistCmdError> {
    let current_id = state
        .playlist
        .get(state.current_index)
        .map(|item| item.id.clone());
    if current_id.as_deref() != Some(item_id) {
        return Ok(AdvanceOutcome::Noop);
    }
    if state.current_index + 1 >= state.playlist.len() {
        return Ok(AdvanceOutcome::Noop);
    }
    let removed = state.playlist.remove(state.current_index);
    state.playback.paused = false;
    reset_timeline(state, ctx.now_ms);
    touch(
        state,
        ctx,
        "playlist.advance",
        json!({"itemId": removed.id, "reason": reason.as_str()}),
    );
    Ok(AdvanceOutcome::Advanced {
        index: state.current_index,
    })
}

/// Read the `reason` field of a `playlist:advance` payload.
pub fn payload_reason(payload: &Value) -> Result<AdvanceReason, PlaylistCmdError> {
    let reason = payload
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    AdvanceReason::parse(reason).ok_or(PlaylistCmdError::BadPayload)
}
