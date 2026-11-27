//! SponsorBlock skips in a synced room (SYNC-259). The server skips, so every
//! member lands on the same frame.
//!
//! When the projected playhead enters a segment whose category the room sets
//! to `skip`, the room records a pending skip. After [`SKIP_GRACE_MS`] the
//! room seeks to the segment end and logs `playback.skip`. An owner or
//! moderator can cancel the pending skip during the grace: the room then
//! plays through that segment instance. An owner or moderator can undo the
//! last skip: the room seeks back to the segment start and plays it through.
//! A seek back before a cancelled segment clears the cancellation, so the
//! segment is skipped again on the next pass. A segment that runs to the end
//! of the item seeks to the duration; the clients' `ended` report then
//! advances the playlist as it does for any finished item.
//!
//! Pure over [`RoomState`]. The room ticker evaluates [`evaluate_skip`] on
//! its cadence; cancel and undo arrive as playback commands.

use bakawatch_schema::instant::from_unix_millis;
use num_traits::ToPrimitive;

use super::{apply_seek_logged, bump, projected_ms};
use crate::room::actionlog::append_with_limit;
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, PlaybackSkipCancelledDetail, PlaybackSkipDetail, PlaybackSkipUndoneDetail,
};
use bakawatch_schema::room::{
    ActionLogEntry, PendingSkip, RoomState, SKIP_GRACE_MS, SkipRecord, SponsorCategory,
    SponsorPlayback, SponsorSegment,
};

/// Whether an evaluation could change the room: the current item has segments
/// and SponsorBlock is on for the room. The ticker skips the write otherwise.
#[must_use]
pub fn sponsor_pending(state: &RoomState) -> bool {
    let settings = state.sponsor_block.clone().unwrap_or_default();
    settings.enabled
        && state
            .playlist
            .first()
            .is_some_and(|item| !item.sponsor_segments.is_empty())
}

/// Segment bounds as signed ms on the item timeline.
fn bounds(segment: &SponsorSegment) -> (i64, i64) {
    (
        segment.start_ms.to_i64().unwrap_or(i64::MAX),
        segment.end_ms.to_i64().unwrap_or(i64::MAX),
    )
}

/// Whole milliseconds of a projected playhead; negative or absurd values
/// read as the nearest bound.
fn whole_ms(ms: f64) -> i64 {
    ms.max(0.0).floor().to_i64().unwrap_or(i64::MAX)
}

/// A signed ms value as the seek target; out of range reads as zero.
fn ms_as_f64(ms: i64) -> f64 {
    ms.to_f64().unwrap_or(0.0)
}

fn empty(item_id: &str) -> SponsorPlayback {
    SponsorPlayback {
        item_id: item_id.to_owned(),
        pending: None,
        cancelled: Vec::new(),
        last_skip: None,
    }
}

fn record(
    state: &mut RoomState,
    detail: ActionLogDetail,
    actor: Option<&str>,
    now_ms: i64,
    limit: u32,
) {
    append_with_limit(
        state,
        ActionLogEntry::with_detail(detail, actor, from_unix_millis(now_ms)),
        limit,
    );
}

/// Store the sponsor block, or drop it when it holds nothing, so rooms
/// without SponsorBlock activity serialize as before.
fn store(state: &mut RoomState, sponsor: SponsorPlayback) {
    state.playback.sponsor =
        if sponsor.pending.is_none() && sponsor.cancelled.is_empty() && sponsor.last_skip.is_none()
        {
            None
        } else {
            Some(Box::new(sponsor))
        };
}

/// The current item's sponsor state, reset when the item changed.
fn current(state: &RoomState, item_id: &str) -> SponsorPlayback {
    match &state.playback.sponsor {
        Some(sponsor) if sponsor.item_id == item_id => (**sponsor).clone(),
        _ => empty(item_id),
    }
}

/// The segment the playhead is in that the room skips and has not cancelled:
/// `(start, end, category)`.
fn active_skip(
    state: &RoomState,
    sponsor: &SponsorPlayback,
    playhead: i64,
) -> Option<(i64, i64, SponsorCategory)> {
    let settings = state.sponsor_block.clone().unwrap_or_default();
    let item = state.playlist.first()?;
    item.sponsor_segments.iter().find_map(|segment| {
        let (start, end) = bounds(segment);
        let inside = playhead >= start && playhead < end;
        (inside && settings.skips(segment.category) && !sponsor.cancelled.contains(&start))
            .then_some((start, end, segment.category))
    })
}

/// Advance the skip state to `now_ms`. Returns true when the state moved (the
/// caller persists it). A state with nothing to do stays untouched.
pub fn evaluate_skip(state: &mut RoomState, now_ms: i64, limit: u32) -> bool {
    let Some(item_id) = state.playlist.first().map(|item| item.id.clone()) else {
        return false;
    };
    let before = state.playback.sponsor.clone();
    let mut sponsor = current(state, &item_id);
    let playhead = whole_ms(projected_ms(state, now_ms));
    // A seek back before a cancelled segment makes it skippable again.
    sponsor.cancelled.retain(|start| playhead >= *start);

    let paused = state.playback.paused;
    let active = if paused {
        None
    } else {
        active_skip(state, &sponsor, playhead)
    };
    let mut fire = None;
    match active {
        None => {
            if sponsor.pending.take().is_some() {
                bump(state, now_ms);
            }
        }
        Some((start, end, category)) => {
            let same = sponsor
                .pending
                .as_ref()
                .is_some_and(|pending| pending.start_ms == start);
            if !same {
                sponsor.pending = Some(PendingSkip {
                    start_ms: start,
                    end_ms: end,
                    category,
                    since_ms: now_ms,
                });
                bump(state, now_ms);
            } else if sponsor
                .pending
                .as_ref()
                .is_some_and(|pending| now_ms.saturating_sub(pending.since_ms) >= SKIP_GRACE_MS)
            {
                fire = sponsor.pending.take();
            }
        }
    }

    if let Some(pending) = fire {
        apply_seek_logged(state, ms_as_f64(pending.end_ms), "", now_ms, limit, false);
        record(
            state,
            ActionLogDetail::PlaybackSkip(PlaybackSkipDetail {
                category: pending.category,
                start_ms: pending.start_ms,
                from_ms: playhead,
                to_ms: pending.end_ms,
            }),
            None,
            now_ms,
            limit,
        );
        sponsor.last_skip = Some(SkipRecord {
            start_ms: pending.start_ms,
            end_ms: pending.end_ms,
            category: pending.category,
            from_ms: playhead,
            at_ms: now_ms,
        });
    }

    store(state, sponsor);
    before != state.playback.sponsor
}

// Owner or moderator cancels the pending skip. Infallible once parsed.
//
/// @channel /api/ws
/// Cancel the pending SponsorBlock skip.
/// The room plays through that segment; without a pending skip nothing changes.
/// @tag playback
/// @send SponsorBlockCancel: $SponsorCancelMessage
/// @openapi message SponsorBlockCancel
/// name: sponsorblock:cancel
pub fn cancel(state: &mut RoomState, actor: &str, now_ms: i64, limit: u32) {
    let Some(item_id) = state.playlist.first().map(|item| item.id.clone()) else {
        return;
    };
    let mut sponsor = current(state, &item_id);
    let Some(pending) = sponsor.pending.take() else {
        return;
    };
    if !sponsor.cancelled.contains(&pending.start_ms) {
        sponsor.cancelled.push(pending.start_ms);
    }
    store(state, sponsor);
    bump(state, now_ms);
    record(
        state,
        ActionLogDetail::PlaybackSkipCancelled(PlaybackSkipCancelledDetail {
            category: pending.category,
            start_ms: pending.start_ms,
            end_ms: pending.end_ms,
        }),
        Some(actor),
        now_ms,
        limit,
    );
}

// Owner or moderator undoes the last automatic skip. Infallible once parsed.
//
/// @channel /api/ws
/// Undo the last automatic SponsorBlock skip.
/// Seeks back to the segment start, which then plays through; without a skip to undo nothing changes.
/// @tag playback
/// @send SponsorBlockUndo: $SponsorUndoMessage
/// @openapi message SponsorBlockUndo
/// name: sponsorblock:undo
pub fn undo(state: &mut RoomState, actor: &str, now_ms: i64, limit: u32) {
    let Some(item_id) = state.playlist.first().map(|item| item.id.clone()) else {
        return;
    };
    let mut sponsor = current(state, &item_id);
    let Some(last) = sponsor.last_skip.take() else {
        return;
    };
    if !sponsor.cancelled.contains(&last.start_ms) {
        sponsor.cancelled.push(last.start_ms);
    }
    let from_ms = whole_ms(projected_ms(state, now_ms));
    apply_seek_logged(state, ms_as_f64(last.start_ms), actor, now_ms, limit, false);
    store(state, sponsor);
    record(
        state,
        ActionLogDetail::PlaybackSkipUndone(PlaybackSkipUndoneDetail {
            category: last.category,
            from_ms,
            to_ms: last.start_ms,
        }),
        Some(actor),
        now_ms,
        limit,
    );
}
