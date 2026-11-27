//! SponsorBlock skips in a synced room. The server skips, so every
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

use crate::instant::from_unix_millis;
use num_traits::ToPrimitive;

use crate::room::action_detail::{
    ActionLogDetail, PlaybackSkipCancelledDetail, PlaybackSkipDetail, PlaybackSkipUndoneDetail,
};
use crate::room::{
    ActionLogEntry, PendingSkip, RoomState, SKIP_GRACE_MS, SkipRecord, SponsorCategory,
    SponsorPlayback,
};

/// Whole milliseconds of a projected playhead; negative or absurd values
/// read as the nearest bound.
fn whole_ms(ms: f64) -> i64 {
    ms.max(0.0).floor().to_i64().unwrap_or(i64::MAX)
}

/// A signed ms value as the seek target; out of range reads as zero.
fn ms_as_f64(ms: i64) -> f64 {
    ms.to_f64().unwrap_or(0.0)
}

fn record(
    state: &mut RoomState,
    detail: ActionLogDetail,
    actor: Option<&str>,
    now_ms: i64,
    limit: u32,
) {
    state.append_with_limit(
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

impl RoomState {
    /// Whether an evaluation could change the room: the current item has segments
    /// and SponsorBlock is on for the room. The ticker skips the write otherwise.
    #[must_use]
    pub fn sponsor_pending(&self) -> bool {
        let settings = self.sponsor_block.clone().unwrap_or_default();
        settings.enabled
            && self
                .playlist
                .first()
                .is_some_and(|item| !item.sponsor_segments.is_empty())
    }
}

impl RoomState {
    /// The current item's sponsor state, reset when the item changed.
    fn current(&self, item_id: &str) -> SponsorPlayback {
        match &self.playback.sponsor {
            Some(sponsor) if sponsor.item_id == item_id => (**sponsor).clone(),
            _ => SponsorPlayback::empty(item_id),
        }
    }
}

impl RoomState {
    /// The segment the playhead is in that the room skips and has not cancelled:
    /// `(start, end, category)`.
    fn active_skip(
        &self,
        sponsor: &SponsorPlayback,
        playhead: i64,
    ) -> Option<(i64, i64, SponsorCategory)> {
        let settings = self.sponsor_block.clone().unwrap_or_default();
        let item = self.playlist.first()?;
        item.sponsor_segments.iter().find_map(|segment| {
            let (start, end) = segment.bounds();
            let inside = playhead >= start && playhead < end;
            (inside && settings.skips(segment.category) && !sponsor.cancelled.contains(&start))
                .then_some((start, end, segment.category))
        })
    }
}

impl RoomState {
    /// Advance the skip state to `now_ms`. Returns true when the state moved (the
    /// caller persists it). A state with nothing to do stays untouched.
    pub fn evaluate_skip(&mut self, now_ms: i64, limit: u32) -> bool {
        let Some(item_id) = self.playlist.first().map(|item| item.id.clone()) else {
            return false;
        };
        let before = self.playback.sponsor.clone();
        let mut sponsor = self.current(&item_id);
        let playhead = whole_ms(self.projected_ms(now_ms));
        // A seek back before a cancelled segment makes it skippable again.
        sponsor.cancelled.retain(|start| playhead >= *start);

        let paused = self.playback.paused;
        let active = if paused {
            None
        } else {
            self.active_skip(&sponsor, playhead)
        };
        let mut fire = None;
        match active {
            None => {
                if sponsor.pending.take().is_some() {
                    self.bump(now_ms);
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
                    self.bump(now_ms);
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
            self.apply_seek_logged(ms_as_f64(pending.end_ms), "", now_ms, limit, false);
            record(
                self,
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

        store(self, sponsor);
        before != self.playback.sponsor
    }
}

impl RoomState {
    // Owner or moderator cancels the pending skip. Infallible once parsed.
    //
    /// @channel /api/ws
    /// Cancel the pending SponsorBlock skip.
    /// The room plays through that segment; without a pending skip nothing changes.
    /// @tag playback
    /// @send SponsorBlockCancel: $SponsorCancelMessage
    /// @openapi message SponsorBlockCancel
    /// name: sponsorblock:cancel
    pub fn cancel(&mut self, actor: &str, now_ms: i64, limit: u32) {
        let Some(item_id) = self.playlist.first().map(|item| item.id.clone()) else {
            return;
        };
        let mut sponsor = self.current(&item_id);
        let Some(pending) = sponsor.pending.take() else {
            return;
        };
        if !sponsor.cancelled.contains(&pending.start_ms) {
            sponsor.cancelled.push(pending.start_ms);
        }
        store(self, sponsor);
        self.bump(now_ms);
        record(
            self,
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
}

impl RoomState {
    // Owner or moderator undoes the last automatic skip. Infallible once parsed.
    //
    /// @channel /api/ws
    /// Undo the last automatic SponsorBlock skip.
    /// Seeks back to the segment start, which then plays through; without a skip to undo nothing changes.
    /// @tag playback
    /// @send SponsorBlockUndo: $SponsorUndoMessage
    /// @openapi message SponsorBlockUndo
    /// name: sponsorblock:undo
    pub fn undo(&mut self, actor: &str, now_ms: i64, limit: u32) {
        let Some(item_id) = self.playlist.first().map(|item| item.id.clone()) else {
            return;
        };
        let mut sponsor = self.current(&item_id);
        let Some(last) = sponsor.last_skip.take() else {
            return;
        };
        if !sponsor.cancelled.contains(&last.start_ms) {
            sponsor.cancelled.push(last.start_ms);
        }
        let from_ms = whole_ms(self.projected_ms(now_ms));
        self.apply_seek_logged(ms_as_f64(last.start_ms), actor, now_ms, limit, false);
        store(self, sponsor);
        record(
            self,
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
}
