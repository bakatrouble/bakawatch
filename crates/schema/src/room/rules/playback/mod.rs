//! Playback commands: play / pause / seek / rate.
//!
//! Pure mutations over [`RoomState`](crate::room::RoomState). Parsing from
//! the flat envelope fields lives in the `parse_*` helpers; persistence and
//! `room:control` fan-out stay with the WS transport. The gate rejects guests
//! first; the `playback:seek` WS bucket runs in the router.
//! Semantics: play/pause reanchor from the projected
//! playhead (client `currentTimeMs` is advisory, only logged), seeks clamp to
//! the item duration when known, `serverNowMs` never moves backwards, and
//! every success bumps `generation` and logs.

use crate::instant::from_unix_millis;

use crate::room::action_detail::{
    ActionLogDetail, PlaybackPauseDetail, PlaybackRateDetail, PlaybackSeekDetail,
};
use crate::room::{ActionLogEntry, RoomState};
use crate::shared::PlaybackCommand;
use crate::ws::ServerMessage;

/// Monotonic server clock: never moves backwards.
fn next_server_now_ms(previous: i64, now_ms: i64) -> i64 {
    previous.saturating_add(1).max(now_ms)
}

/// `room:control` after a playback mutation: generation,
/// playback state, current index, update time, and the wall-clock publish
/// time — never the playback timeline stamp.
#[must_use]
pub fn control_event(state: &RoomState, server_wall_now_ms: i64) -> ServerMessage {
    ServerMessage::room_control_playback(state, server_wall_now_ms)
}

pub mod sponsor;
pub mod wait;

impl RoomState {
    /// Projected playhead: frozen at the anchor while paused, else advanced by
    /// elapsed wall-clock × rate, capped at the
    /// current item's known duration so an unpaused room never runs past the end
    /// of the clip. Unknown durations (no `durationSeconds`/`durationMs` extra)
    /// behave as before.
    #[allow(
        clippy::cast_precision_loss,
        reason = "wall-clock ms fit exactly in f64 for millennia."
    )]
    #[must_use]
    pub fn projected_ms(&self, now_ms: i64) -> f64 {
        if self.playback.paused {
            return self.playback.timeline_anchor_ms as f64;
        }
        let elapsed = now_ms.saturating_sub(self.playback.server_now_ms).max(0) as f64;
        let raw = self.playback.timeline_anchor_ms as f64 + elapsed * self.playback.playback_rate;
        if let Some(item) = self.playlist.first()
            && let Some(duration) = item.known_duration_ms()
        {
            raw.min(duration as f64)
        } else {
            raw
        }
    }
}

impl RoomState {
    /// Every success bumps `generation` and stamps `updated_at`.
    fn bump(&mut self, now_ms: i64) {
        self.generation = self.generation.saturating_add(1);
        self.updated_at = from_unix_millis(now_ms);
    }
}

impl RoomState {
    fn log(&mut self, detail: ActionLogDetail, actor_id: &str, now_ms: i64, limit: u32) {
        self.append_with_limit(
            ActionLogEntry::with_detail(detail, Some(actor_id), from_unix_millis(now_ms)),
            limit,
        );
    }
}

impl RoomState {
    /// Freeze the projected playhead into the anchor and restart the server clock
    /// at `now_ms`. Returns the frozen position in ms.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "projection clamped non-negative; `as` saturates on absurd inputs."
    )]
    fn reanchor(&mut self, now_ms: i64) -> i64 {
        let at_ms = self.projected_ms(now_ms).max(0.0).floor() as i64;
        self.playback.timeline_anchor_ms = at_ms;
        self.playback.server_now_ms = next_server_now_ms(self.playback.server_now_ms, now_ms);
        at_ms
    }
}

impl RoomState {
    /// Shared play/pause body: reanchor from the projection, flip the flag,
    /// advance the clock, log. Client time is advisory only — trusting it caused
    /// cross-peer seek storms. A user play or pause first ends any buffering wait
    /// (see [`wait`]).
    ///
    /// A command that asks for the state the room is already in changes nothing:
    /// no reanchor, no bump, no log, and the buffering wait is left alone. Two
    /// viewers pressing the same button (or a stale view toggling) therefore
    /// produce one transition. Returns whether the state moved.
    fn set_paused(
        &mut self,
        paused: bool,
        client_ms: Option<f64>,
        actor: &str,
        now_ms: i64,
        limit: u32,
    ) -> bool {
        if self.playback.paused == paused {
            return false;
        }
        self.end_for_user(!paused, actor, now_ms, limit);
        let at_ms = self.reanchor(now_ms);
        self.playback.paused = paused;
        self.bump(now_ms);
        let detail = PlaybackPauseDetail {
            at_ms,
            client_current_time_ms: client_ms,
        };
        self.log(
            if paused {
                ActionLogDetail::PlaybackPause(detail)
            } else {
                ActionLogDetail::PlaybackUnpause(detail)
            },
            actor,
            now_ms,
            limit,
        );
        true
    }
}

impl RoomState {
    // Unpause. Infallible once parsed. Returns false when already playing.
    //
    /// @channel /api/ws
    /// Resume playback.
    /// Reanchors from the projected playhead; bumps generation. A play while
    /// already playing changes nothing.
    /// @tag playback
    /// @send PlaybackPlay: $PlaybackPlayMessage
    /// @openapi message PlaybackPlay
    /// name: playback:play
    pub fn apply_play(
        &mut self,
        client_ms: Option<f64>,
        actor: &str,
        now_ms: i64,
        limit: u32,
    ) -> bool {
        self.set_paused(false, client_ms, actor, now_ms, limit)
    }
}

impl RoomState {
    // Pause. Infallible once parsed. Returns false when already paused.
    //
    /// @channel /api/ws
    /// Pause playback.
    /// Reanchors from the projected playhead; bumps generation. A pause while
    /// already paused changes nothing.
    /// @tag playback
    /// @send PlaybackPause: $PlaybackPauseMessage
    /// @openapi message PlaybackPause
    /// name: playback:pause
    pub fn apply_pause(
        &mut self,
        client_ms: Option<f64>,
        actor: &str,
        now_ms: i64,
        limit: u32,
    ) -> bool {
        self.set_paused(true, client_ms, actor, now_ms, limit)
    }
}

impl RoomState {
    // Seek: snap the anchor to `target_ms`, clamped to the item duration when
    // known. Infallible once parsed. `log_entry == false` is an in-progress
    // scrub report: the position still moves for everyone (so the room follows
    // the scrub), but no action-log entry is written, so one scrub is one entry
    // at its end.
    //
    /// @channel /api/ws
    /// Seek to a timestamp.
    /// Clamped to the item duration; serverNowMs never moves backwards.
    /// @tag playback
    /// @send PlaybackSeek: $PlaybackSeekMessage
    /// @openapi message PlaybackSeek
    /// name: playback:seek
    #[allow(
        clippy::cast_possible_truncation,
        reason = "seeks clamped non-negative and to duration; `as` saturates on absurd inputs."
    )]
    pub fn apply_seek_logged(
        &mut self,
        target_ms: f64,
        actor: &str,
        now_ms: i64,
        limit: u32,
        log_entry: bool,
    ) {
        let from_ms = self.projected_ms(now_ms).max(0.0).floor() as i64;
        let mut to_ms = target_ms.floor() as i64;
        if let Some(item) = self.playlist.first()
            && let Some(duration) = item.known_duration_ms()
        {
            to_ms = to_ms.min(duration);
        }
        self.playback.timeline_anchor_ms = to_ms;
        self.playback.server_now_ms = next_server_now_ms(self.playback.server_now_ms, now_ms);
        self.bump(now_ms);
        if log_entry {
            self.log(
                ActionLogDetail::PlaybackSeek(PlaybackSeekDetail { from_ms, to_ms }),
                actor,
                now_ms,
                limit,
            );
        }
    }
}

impl RoomState {
    // Rate change: freeze the projected playhead as the anchor first so time
    // stays continuous. Infallible once parsed.
    //
    /// @channel /api/ws
    /// Set the playback rate.
    /// Applies to the anchor; the projected playhead follows.
    /// @tag playback
    /// @send PlaybackRate: $PlaybackRateMessage
    /// @openapi message PlaybackRate
    /// name: playback:rate
    #[allow(
        clippy::cast_possible_truncation,
        reason = "projection clamped non-negative; `as` saturates on absurd inputs."
    )]
    pub fn apply_rate(&mut self, rate: f64, actor: &str, now_ms: i64, limit: u32) {
        self.playback.timeline_anchor_ms = self.projected_ms(now_ms).max(0.0).floor() as i64;
        self.playback.server_now_ms = next_server_now_ms(self.playback.server_now_ms, now_ms);
        self.playback.playback_rate = rate;
        self.bump(now_ms);
        self.log(
            ActionLogDetail::PlaybackRate(PlaybackRateDetail {
                playback_rate: rate,
            }),
            actor,
            now_ms,
            limit,
        );
    }
}

impl RoomState {
    /// Apply one decoded playback command. Infallible: [`PlaybackCommand`](crate::shared::PlaybackCommand)
    /// validated the shape and the ranges, so this only mutates. Returns `false`
    /// when the command changed nothing (a play or pause the room already is in);
    /// the caller then skips the room-wide fan-out.
    pub fn apply_command(
        &mut self,
        cmd: &PlaybackCommand,
        actor: &str,
        now_ms: i64,
        limit: u32,
    ) -> bool {
        match cmd {
            PlaybackCommand::Play(msg) => {
                self.apply_play(msg.current_time_ms, actor, now_ms, limit)
            }
            PlaybackCommand::Pause(msg) => {
                self.apply_pause(msg.current_time_ms, actor, now_ms, limit)
            }
            PlaybackCommand::Seek(msg) => {
                // `inProgress: true` marks a scrub report from the player (not logged).
                let log_entry = msg.in_progress != Some(true);
                self.apply_seek_logged(msg.target_ms, actor, now_ms, limit, log_entry);
                true
            }
            PlaybackCommand::Rate(msg) => {
                self.apply_rate(msg.playback_rate, actor, now_ms, limit);
                true
            }
            PlaybackCommand::SponsorCancel(_) => {
                self.cancel(actor, now_ms, limit);
                true
            }
            PlaybackCommand::SponsorUndo(_) => {
                self.undo(actor, now_ms, limit);
                true
            }
        }
    }
}
