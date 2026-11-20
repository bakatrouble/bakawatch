//! Playback commands: play / pause / seek / rate / loop (`PLAN.md` §2.3, T11).
//!
//! Pure mutations over [`RoomState`](super::state::RoomState). Parsing from
//! the flat envelope fields lives in the `parse_*` helpers; persistence and
//! `room:control` fan-out stay with the WS transport. The gate rejects guests
//! first; the `playback:seek` WS bucket (§2.7) runs in the router.
//! Semantics mirror the old app: play/pause reanchor from the projected
//! playhead (client `currentTimeMs` is advisory, only logged), seeks clamp to
//! the item duration when known, `serverNowMs` never moves backwards, and
//! every success bumps `generation` + `structural_revision` and logs.

use serde_json::{Value, json};

use super::actionlog::append_with_limit;
use super::state::{ActionLogEntry, LoopMode, PlaylistItem, RoomState};
use crate::ws_schema::s2c::{RoomControlMessage, RoomControlPayload, RoomPlaybackPayload};

/// Position cap (ms): one day, as in the old zod bounds. Larger is rejected.
pub const MAX_POSITION_MS: f64 = 86_400_000.0;
/// `playback:rate` bounds from the old schema (0.25–3.0). Out-of-range is
/// rejected, never clamped.
pub const MIN_PLAYBACK_RATE: f64 = 0.25;
/// `playback:rate` upper bound.
pub const MAX_PLAYBACK_RATE: f64 = 3.0;

/// The six C2S playback commands (`PLAN.md` §2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaybackOp {
    Play,
    Pause,
    Seek,
    Rate,
    LoopVideo,
    LoopPlaylist,
}

impl PlaybackOp {
    /// All six commands, for router registration.
    pub const ALL: [Self; 6] = [
        Self::Play,
        Self::Pause,
        Self::Seek,
        Self::Rate,
        Self::LoopVideo,
        Self::LoopPlaylist,
    ];

    /// Wire message type.
    #[must_use]
    pub fn message_type(self) -> &'static str {
        match self {
            Self::Play => "playback:play",
            Self::Pause => "playback:pause",
            Self::Seek => "playback:seek",
            Self::Rate => "playback:rate",
            Self::LoopVideo => "playback:loop:video",
            Self::LoopPlaylist => "playback:loop:playlist",
        }
    }

    /// Parse a wire message type.
    #[must_use]
    pub fn from_message_type(msg_type: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|op| op.message_type() == msg_type)
            .copied()
    }
}

/// Handler failure: only `invalid_payload` (guests never get this far).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackError {
    InvalidPayload,
}

fn required_number(payload: &Value, field: &str) -> Result<f64, PlaybackError> {
    payload
        .get(field)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or(PlaybackError::InvalidPayload)
}

fn optional_number(payload: &Value, field: &str) -> Result<Option<f64>, PlaybackError> {
    match payload.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or(PlaybackError::InvalidPayload),
    }
}

/// Play/pause `currentTimeMs`: optional, advisory, `0..=1 day`.
pub fn parse_current_time_ms(payload: &Value) -> Result<Option<f64>, PlaybackError> {
    let current = optional_number(payload, "currentTimeMs")?;
    if current.is_some_and(|v| v < 0.0 || v > MAX_POSITION_MS) {
        return Err(PlaybackError::InvalidPayload);
    }
    Ok(current)
}

/// Seek `targetMs`: required, `0..=1 day`. Duration clamping is in [`apply_seek`].
pub fn parse_target_ms(payload: &Value) -> Result<f64, PlaybackError> {
    let target = required_number(payload, "targetMs")?;
    if target < 0.0 || target > MAX_POSITION_MS {
        return Err(PlaybackError::InvalidPayload);
    }
    Ok(target)
}

/// `playbackRate`: required, `0.25..=3.0`.
pub fn parse_rate(payload: &Value) -> Result<f64, PlaybackError> {
    let rate = required_number(payload, "playbackRate")?;
    if rate < MIN_PLAYBACK_RATE || rate > MAX_PLAYBACK_RATE {
        return Err(PlaybackError::InvalidPayload);
    }
    Ok(rate)
}

/// Loop `mode`: `off` / `once` / `always`.
pub fn parse_loop_mode(payload: &Value) -> Result<LoopMode, PlaybackError> {
    match payload.get("mode") {
        Some(value) => {
            serde_json::from_value(value.clone()).map_err(|_| PlaybackError::InvalidPayload)
        }
        None => Err(PlaybackError::InvalidPayload),
    }
}

/// Projected playhead: frozen at the anchor while paused, else advanced by
/// elapsed wall-clock × rate (old `resolveCurrentTimelineMs`), capped at the
/// current item's known duration so an unpaused room never runs past the end
/// of the clip. Unknown durations (no `durationSeconds`/`durationMs` extra)
/// behave as before.
pub(crate) fn projected_ms(state: &RoomState, now_ms: i64) -> f64 {
    if state.playback.paused {
        return state.playback.timeline_anchor_ms as f64;
    }
    let elapsed = now_ms.saturating_sub(state.playback.server_now_ms).max(0) as f64;
    let raw = state.playback.timeline_anchor_ms as f64 + elapsed * state.playback.playback_rate;
    if let Some(item) = state.playlist.get(state.current_index)
        && let Some(duration) = item_duration_ms(item)
    {
        raw.min(duration as f64)
    } else {
        raw
    }
}

/// Monotonic server clock: never moves backwards (old `nextMonotonicMs`).
fn next_server_now_ms(previous: i64, now_ms: i64) -> i64 {
    previous.saturating_add(1).max(now_ms)
}

/// Current item duration in ms when known: `durationSeconds` (old wire name)
/// or `durationMs` in the item extras. Non-positive/non-finite is unknown.
/// `pub(crate)` so the advance op reuses the same duration source.
pub(crate) fn item_duration_ms(item: &PlaylistItem) -> Option<i64> {
    let seconds = item.extra.get("durationSeconds").and_then(Value::as_f64);
    let millis = item.extra.get("durationMs").and_then(Value::as_f64);
    let ms = match (seconds, millis) {
        (Some(s), _) if s.is_finite() && s > 0.0 => s * 1000.0,
        (_, Some(m)) if m.is_finite() && m > 0.0 => m,
        _ => return None,
    };
    if ms.is_finite() && ms > 0.0 && ms <= i64::MAX as f64 {
        Some(ms.floor() as i64)
    } else {
        None
    }
}

/// Every success bumps `generation` + `structural_revision` (old
/// `bumpRoomRevisions`) and stamps `updated_at`.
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

/// Shared play/pause body: reanchor from the projection, flip the flag,
/// advance the clock, log. Client time is advisory only — trusting it caused
/// cross-peer seek storms in the old app.
fn set_paused(
    state: &mut RoomState,
    paused: bool,
    client_ms: Option<f64>,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    let at_ms = projected_ms(state, now_ms).max(0.0).floor() as i64;
    state.playback.timeline_anchor_ms = at_ms;
    state.playback.paused = paused;
    state.playback.server_now_ms = next_server_now_ms(state.playback.server_now_ms, now_ms);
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
}

/// Unpause. Infallible once parsed.
pub fn apply_play(
    state: &mut RoomState,
    client_ms: Option<f64>,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    set_paused(state, false, client_ms, actor, now_ms, limit);
}

/// Pause. Infallible once parsed.
pub fn apply_pause(
    state: &mut RoomState,
    client_ms: Option<f64>,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    set_paused(state, true, client_ms, actor, now_ms, limit);
}

/// Seek: snap the anchor to `target_ms`, clamped to the item duration when
/// known. Infallible once parsed.
pub fn apply_seek(state: &mut RoomState, target_ms: f64, actor: &str, now_ms: i64, limit: u32) {
    apply_seek_logged(state, target_ms, actor, now_ms, limit, true);
}

/// Seek with an explicit log decision. `log_entry == false` is an in-progress
/// scrub report: the position still moves for everyone (so the room follows the
/// scrub), but no action-log entry is written, so one scrub is one entry at its end.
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
    if let Some(item) = state.playlist.get(state.current_index)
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

/// Rate change: freeze the projected playhead as the anchor first so time
/// stays continuous. Infallible once parsed.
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
/// transition to record (mirrors the old handler returning true).
fn set_loop(
    state: &mut RoomState,
    video: bool,
    mode: LoopMode,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    let previous = if video {
        std::mem::replace(&mut state.playback.video_loop, mode)
    } else {
        std::mem::replace(&mut state.playback.playlist_loop, mode)
    };
    bump(state, now_ms);
    if previous != mode {
        log(
            state,
            "playback:loop",
            actor,
            now_ms,
            json!({
                "scope": if video { "video" } else { "playlist" },
                "previousMode": previous, "nextMode": mode, "enabled": mode != LoopMode::Off,
            }),
            limit,
        );
    }
}

/// Video loop mode. Infallible once parsed.
pub fn apply_loop_video(
    state: &mut RoomState,
    mode: LoopMode,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    set_loop(state, true, mode, actor, now_ms, limit);
}

/// Playlist loop mode. Infallible once parsed.
pub fn apply_loop_playlist(
    state: &mut RoomState,
    mode: LoopMode,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    set_loop(state, false, mode, actor, now_ms, limit);
}

/// Parse `payload` for `op` and apply it. `Err` means nack `invalid_payload`.
pub fn apply_op(
    state: &mut RoomState,
    op: PlaybackOp,
    payload: &Value,
    actor: &str,
    now_ms: i64,
    limit: u32,
) -> Result<(), PlaybackError> {
    match op {
        PlaybackOp::Play => {
            apply_play(state, parse_current_time_ms(payload)?, actor, now_ms, limit)
        }
        PlaybackOp::Pause => {
            apply_pause(state, parse_current_time_ms(payload)?, actor, now_ms, limit)
        }
        PlaybackOp::Seek => {
            // `inProgress: true` marks a scrub report from the player (not logged).
            let log_entry = payload.get("inProgress").and_then(Value::as_bool) != Some(true);
            apply_seek_logged(
                state,
                parse_target_ms(payload)?,
                actor,
                now_ms,
                limit,
                log_entry,
            );
        }
        PlaybackOp::Rate => apply_rate(state, parse_rate(payload)?, actor, now_ms, limit),
        PlaybackOp::LoopVideo => {
            apply_loop_video(state, parse_loop_mode(payload)?, actor, now_ms, limit)
        }
        PlaybackOp::LoopPlaylist => {
            apply_loop_playlist(state, parse_loop_mode(payload)?, actor, now_ms, limit);
        }
    }
    Ok(())
}

/// `room:control` after a playback mutation (`PLAN.md` §2.3): generation,
/// playback state, current index, update time, and the wall-clock publish
/// time — never the playback timeline stamp.
#[must_use]
pub fn control_event(state: &RoomState, server_wall_now_ms: i64) -> Value {
    let message = RoomControlMessage {
        msg_type: "room:control".to_owned(),
        room_id: state.room_id.clone(),
        payload: RoomControlPayload::Playback(RoomPlaybackPayload {
            generation: state.generation,
            playback: state.playback.clone(),
            current_index: state.current_index,
            updated_at: state.updated_at,
            server_wall_now_ms,
        }),
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}
