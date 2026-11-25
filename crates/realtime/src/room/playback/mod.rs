//! Playback commands: play / pause / seek / rate / loop.
//!
//! Pure mutations over [`RoomState`](bakawatch_schema::room::RoomState). Parsing from
//! the flat envelope fields lives in the `parse_*` helpers; persistence and
//! `room:control` fan-out stay with the WS transport. The gate rejects guests
//! first; the `playback:seek` WS bucket runs in the router.
//! Semantics: play/pause reanchor from the projected
//! playhead (client `currentTimeMs` is advisory, only logged), seeks clamp to
//! the item duration when known, `serverNowMs` never moves backwards, and
//! every success bumps `generation` + `structural_revision` and logs.

use serde_json::{Value, json};

use crate::room::actionlog::append_with_limit;
use bakawatch_schema::room::{ActionLogEntry, LoopMode, PlaylistItem, RoomState};
use bakawatch_schema::shared::PlaybackCommand;
use bakawatch_schema::shared::RoomControlMessage;

/// Projected playhead: frozen at the anchor while paused, else advanced by
/// elapsed wall-clock × rate, capped at the
/// current item's known duration so an unpaused room never runs past the end
/// of the clip. Unknown durations (no `durationSeconds`/`durationMs` extra)
/// behave as before.
#[allow(
    clippy::cast_precision_loss,
    reason = "wall-clock ms fit exactly in f64 for millennia."
)]
pub(crate) fn projected_ms(state: &RoomState, now_ms: i64) -> f64 {
    if state.playback.paused {
        return state.playback.timeline_anchor_ms as f64;
    }
    let elapsed = now_ms.saturating_sub(state.playback.server_now_ms).max(0) as f64;
    let raw = state.playback.timeline_anchor_ms as f64 + elapsed * state.playback.playback_rate;
    if let Some(item) = state.playlist.first()
        && let Some(duration) = item_duration_ms(item)
    {
        raw.min(duration as f64)
    } else {
        raw
    }
}

/// Monotonic server clock: never moves backwards.
fn next_server_now_ms(previous: i64, now_ms: i64) -> i64 {
    previous.saturating_add(1).max(now_ms)
}

/// Current item duration in ms when known: `durationSeconds`
/// or `durationMs` in the item extras. Non-positive/non-finite is unknown.
/// `pub(crate)` so the advance op reuses the same duration source.
pub(crate) fn item_duration_ms(item: &PlaylistItem) -> Option<i64> {
    item.duration_ms()
}

/// Every success bumps `generation` + `structural_revision`
/// and stamps `updated_at`.
fn bump(state: &mut RoomState, now_ms: i64) {
    state.generation = state.generation.saturating_add(1);
    state.structural_revision = state.structural_revision.saturating_add(1);
    state.updated_at = now_ms;
}

fn log(
    state: &mut RoomState,
    action: &str,
    actor_id: &str,
    now_ms: i64,
    detail: Value,
    limit: u32,
) {
    append_with_limit(
        state,
        ActionLogEntry {
            action: action.to_owned(),
            actor_id: Some(actor_id.to_owned()),
            at: now_ms,
            detail: Some(detail),
        },
        limit,
    );
}

/// Freeze the projected playhead into the anchor and restart the server clock
/// at `now_ms`. Returns the frozen position in ms.
#[allow(
    clippy::cast_possible_truncation,
    reason = "projection clamped non-negative; `as` saturates on absurd inputs."
)]
fn reanchor(state: &mut RoomState, now_ms: i64) -> i64 {
    let at_ms = projected_ms(state, now_ms).max(0.0).floor() as i64;
    state.playback.timeline_anchor_ms = at_ms;
    state.playback.server_now_ms = next_server_now_ms(state.playback.server_now_ms, now_ms);
    at_ms
}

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
    state: &mut RoomState,
    paused: bool,
    client_ms: Option<f64>,
    actor: &str,
    now_ms: i64,
    limit: u32,
) -> bool {
    if state.playback.paused == paused {
        return false;
    }
    wait::end_for_user(state, !paused, actor, now_ms, limit);
    let at_ms = reanchor(state, now_ms);
    state.playback.paused = paused;
    bump(state, now_ms);
    let mut detail = json!({ "atMs": at_ms });
    if let Some(client) = client_ms {
        detail["clientCurrentTimeMs"] = json!(client);
    }
    log(
        state,
        if paused {
            "playback:pause"
        } else {
            "playback:unpause"
        },
        actor,
        now_ms,
        detail,
        limit,
    );
    true
}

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
    state: &mut RoomState,
    client_ms: Option<f64>,
    actor: &str,
    now_ms: i64,
    limit: u32,
) -> bool {
    set_paused(state, false, client_ms, actor, now_ms, limit)
}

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
    state: &mut RoomState,
    client_ms: Option<f64>,
    actor: &str,
    now_ms: i64,
    limit: u32,
) -> bool {
    set_paused(state, true, client_ms, actor, now_ms, limit)
}

// Seek: snap the anchor to `target_ms`, clamped to the item duration when
// known. Infallible once parsed.
//
/// @channel /api/ws
/// Seek to a timestamp.
/// Clamped to the item duration; serverNowMs never moves backwards.
/// @tag playback
/// @send PlaybackSeek: $PlaybackSeekMessage
/// @openapi message PlaybackSeek
/// name: playback:seek
pub fn apply_seek(state: &mut RoomState, target_ms: f64, actor: &str, now_ms: i64, limit: u32) {
    apply_seek_logged(state, target_ms, actor, now_ms, limit, true);
}

/// Seek with an explicit log decision. `log_entry == false` is an in-progress
/// scrub report: the position still moves for everyone (so the room follows the
/// scrub), but no action-log entry is written, so one scrub is one entry at its end.
#[allow(
    clippy::cast_possible_truncation,
    reason = "seeks clamped non-negative and to duration; `as` saturates on absurd inputs."
)]
pub fn apply_seek_logged(
    state: &mut RoomState,
    target_ms: f64,
    actor: &str,
    now_ms: i64,
    limit: u32,
    log_entry: bool,
) {
    let from_ms = projected_ms(state, now_ms).max(0.0).floor() as i64;
    let mut to_ms = target_ms.floor() as i64;
    if let Some(item) = state.playlist.first()
        && let Some(duration) = item_duration_ms(item)
    {
        to_ms = to_ms.min(duration);
    }
    state.playback.timeline_anchor_ms = to_ms;
    state.playback.server_now_ms = next_server_now_ms(state.playback.server_now_ms, now_ms);
    bump(state, now_ms);
    if log_entry {
        log(
            state,
            "playback:seek",
            actor,
            now_ms,
            json!({ "fromMs": from_ms, "toMs": to_ms }),
            limit,
        );
    }
}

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
pub fn apply_rate(state: &mut RoomState, rate: f64, actor: &str, now_ms: i64, limit: u32) {
    state.playback.timeline_anchor_ms = projected_ms(state, now_ms).max(0.0).floor() as i64;
    state.playback.server_now_ms = next_server_now_ms(state.playback.server_now_ms, now_ms);
    state.playback.playback_rate = rate;
    bump(state, now_ms);
    log(
        state,
        "playback:rate",
        actor,
        now_ms,
        json!({ "playbackRate": rate }),
        limit,
    );
}

/// Shared loop body. Unchanged modes still bump but log nothing: there is no
/// transition to record.
fn set_video_loop(state: &mut RoomState, mode: LoopMode, actor: &str, now_ms: i64, limit: u32) {
    let previous = std::mem::replace(&mut state.playback.video_loop, mode);
    bump(state, now_ms);
    if previous != mode {
        log(
            state,
            "playback:loop",
            actor,
            now_ms,
            json!({
                "scope": "video",
                "previousMode": previous, "nextMode": mode, "enabled": mode != LoopMode::Off,
            }),
            limit,
        );
    }
}

// Video loop mode. Infallible once parsed.
//
/// @channel /api/ws
/// Set the video loop mode.
/// One of off, once, always.
/// @tag playback
/// @send PlaybackLoopVideo: $PlaybackLoopVideoMessage
/// @openapi message PlaybackLoopVideo
/// name: playback:loop:video
pub fn apply_loop_video(
    state: &mut RoomState,
    mode: LoopMode,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    set_video_loop(state, mode, actor, now_ms, limit);
}

/// Apply one decoded playback command. Infallible: [`decode_command`]
/// validated the shape and the ranges, so this only mutates. Returns `false`
/// when the command changed nothing (a play or pause the room already is in);
/// the caller then skips the room-wide fan-out.
pub fn apply_command(
    state: &mut RoomState,
    cmd: &PlaybackCommand,
    actor: &str,
    now_ms: i64,
    limit: u32,
) -> bool {
    match cmd {
        PlaybackCommand::Play(msg) => apply_play(state, msg.current_time_ms, actor, now_ms, limit),
        PlaybackCommand::Pause(msg) => {
            apply_pause(state, msg.current_time_ms, actor, now_ms, limit)
        }
        PlaybackCommand::Seek(msg) => {
            // `inProgress: true` marks a scrub report from the player (not logged).
            let log_entry = msg.in_progress != Some(true);
            apply_seek_logged(state, msg.target_ms, actor, now_ms, limit, log_entry);
            true
        }
        PlaybackCommand::Rate(msg) => {
            apply_rate(state, msg.playback_rate, actor, now_ms, limit);
            true
        }
        PlaybackCommand::LoopVideo(msg) => {
            apply_loop_video(state, msg.mode, actor, now_ms, limit);
            true
        }
        PlaybackCommand::SponsorCancel(_) => {
            sponsor::cancel(state, actor, now_ms, limit);
            true
        }
        PlaybackCommand::SponsorUndo(_) => {
            sponsor::undo(state, actor, now_ms, limit);
            true
        }
    }
}

/// `room:control` after a playback mutation: generation,
/// playback state, current index, update time, and the wall-clock publish
/// time — never the playback timeline stamp.
#[must_use]
pub fn control_event(state: &RoomState, server_wall_now_ms: i64) -> Value {
    serde_json::to_value(RoomControlMessage::playback(state, server_wall_now_ms))
        .unwrap_or(Value::Null)
}

pub mod sponsor;
pub mod wait;

#[cfg(test)]
mod timeline_tests;
#[cfg(test)]
mod toggle_tests;
#[cfg(test)]
mod wait_tests;
