//! Buffering wait: a moderator or owner whose player stalls holds the room.
//!
//! A waited-on viewer (owner or moderator) whose presence reports `loading`
//! for at least [`WAIT_THRESHOLD_MS`] pauses the room for everyone: `paused`
//! turns true and `wait` lists the viewers. The wait ends when none of them is
//! loading any more, and playback resumes if the wait paused it. A stall that
//! reaches [`WAIT_CAP_MS`] stops being waited on and is named in
//! `stallNotice`. Guests never start a wait. A user play releases the current
//! stalls (waived until they stop loading); a user pause cancels a wait only
//! when the room is playing (a pause on a room the wait already holds changes
//! nothing, see [`super::set_paused`]).
//!
//! Pure over [`RoomState`]; the room ticker evaluates it on its cadence and
//! persists the result with a compare-and-set write.

use bakawatch_schema::instant::from_unix_millis;

use super::{bump, reanchor};
use crate::room::actionlog::append_with_limit;
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, PlaybackWaitEndDetail, PlaybackWaitStartDetail, WaitEndReason,
};
use bakawatch_schema::room::{
    ActionLogEntry, Participant, PlaybackWait, Role, RoomState, StallNotice,
};

/// A stall must last this long (ms) before the room waits for it.
pub const WAIT_THRESHOLD_MS: i64 = 500;
/// Longest wait for one stall (ms); past it the viewer is dropped from the wait.
pub const WAIT_CAP_MS: i64 = 30_000;

fn waited_on(role: Role) -> bool {
    matches!(role, Role::Owner | Role::Moderator)
}

/// Start time (ms) of a waited-on viewer's current stall, when it has one.
fn stall_start(participant: &Participant) -> Option<i64> {
    let since = participant.presence.loading_since_ms;
    (waited_on(participant.role) && participant.presence.loading && since > 0).then_some(since)
}

/// Whether an evaluation could change the room: a wait is active, or a
/// waited-on viewer reports a stall. The ticker skips the write otherwise.
#[must_use]
pub fn wait_pending(state: &RoomState) -> bool {
    state.playback.wait.is_some()
        || state
            .participants
            .values()
            .any(|participant| stall_start(participant).is_some())
}

/// Advance the buffering wait to `now_ms`. Returns true when the state moved
/// (the caller persists it); a state with nothing to do stays untouched.
pub fn evaluate_wait(state: &mut RoomState, now_ms: i64, limit: u32) -> bool {
    // A waived stall stops being waived once its viewer stops loading.
    let participants = &state.participants;
    state
        .playback
        .waived
        .retain(|uid, since| participants.get(uid).and_then(stall_start) == Some(*since));
    if let Some(wait) = state.playback.wait.clone()
        && !state.playback.paused
    {
        // Something unpaused the room outside the wait rules: the wait is void.
        state.playback.wait = None;
        record_end(state, &wait, WaitEndReason::Cancelled, now_ms, limit);
        return true;
    }
    let mut ready = Vec::new();
    let mut expired = Vec::new();
    for (uid, participant) in &state.participants {
        let Some(since) = stall_start(participant) else {
            continue;
        };
        let age = now_ms.saturating_sub(since);
        if age >= WAIT_CAP_MS {
            expired.push(uid.clone());
        } else if age >= WAIT_THRESHOLD_MS && state.playback.waived.get(uid) != Some(&since) {
            ready.push(uid.clone());
        }
    }
    ready.sort();
    expired.sort();
    match state.playback.wait.clone() {
        None => start(state, ready, now_ms, limit),
        Some(wait) => update(state, &wait, ready, &expired, now_ms, limit),
    }
}

/// No wait yet: a stalled moderator or owner holds a playing room.
fn start(state: &mut RoomState, ready: Vec<String>, now_ms: i64, limit: u32) -> bool {
    if ready.is_empty() || state.playback.paused {
        return false;
    }
    reanchor(state, now_ms);
    state.playback.paused = true;
    let item_id = state.playlist.first().map(|item| item.id.clone());
    let detail = ActionLogDetail::PlaybackWaitStart(PlaybackWaitStartDetail {
        viewers: ready.clone(),
        item_id: item_id.clone(),
    });
    state.playback.wait = Some(PlaybackWait {
        since_ms: now_ms,
        viewers: ready,
        capped: Vec::new(),
    });
    bump(state, now_ms);
    tracing::info!(item = ?item_id, "room buffering wait started");
    record(state, detail, None, now_ms, limit);
    true
}

/// A wait is running: resume when no one is held, else refresh who is held.
fn update(
    state: &mut RoomState,
    wait: &PlaybackWait,
    ready: Vec<String>,
    expired: &[String],
    now_ms: i64,
    limit: u32,
) -> bool {
    let mut capped = wait.capped.clone();
    for uid in expired {
        if wait.viewers.contains(uid) && !capped.contains(uid) {
            capped.push(uid.clone());
        }
    }
    capped.sort();
    if ready.is_empty() {
        end_resumed(state, wait, &capped, now_ms, limit);
        return true;
    }
    if ready == wait.viewers && capped == wait.capped {
        return false;
    }
    state.playback.wait = Some(PlaybackWait {
        since_ms: wait.since_ms,
        viewers: ready,
        capped,
    });
    bump(state, now_ms);
    true
}

/// Nobody is held any more: resume playback from the frozen position.
fn end_resumed(
    state: &mut RoomState,
    wait: &PlaybackWait,
    capped: &[String],
    now_ms: i64,
    limit: u32,
) {
    reanchor(state, now_ms);
    state.playback.paused = false;
    state.playback.wait = None;
    if !capped.is_empty() {
        state.playback.stall_notice = Some(StallNotice {
            user_ids: capped.to_vec(),
            at_ms: now_ms,
        });
    }
    bump(state, now_ms);
    let reason = if capped.is_empty() {
        WaitEndReason::Resumed
    } else {
        WaitEndReason::Capped
    };
    record(
        state,
        ActionLogDetail::PlaybackWaitEnd(PlaybackWaitEndDetail {
            reason,
            waited_ms: now_ms.saturating_sub(wait.since_ms),
            viewers: Vec::new(),
            capped: capped.to_vec(),
        }),
        None,
        now_ms,
        limit,
    );
}

/// A user's play (`playing == true`) releases the stalls the wait holds;
/// their current episodes are waived. A user's pause cancels the wait. Runs
/// before the play/pause itself, while the projection is still frozen.
pub(super) fn end_for_user(
    state: &mut RoomState,
    playing: bool,
    actor: &str,
    now_ms: i64,
    limit: u32,
) {
    let Some(wait) = state.playback.wait.take() else {
        return;
    };
    if playing {
        for uid in &wait.viewers {
            if let Some(since) = state.participants.get(uid).and_then(stall_start) {
                state.playback.waived.insert(uid.clone(), since);
            }
        }
    }
    let reason = if playing {
        WaitEndReason::Released
    } else {
        WaitEndReason::Cancelled
    };
    record_end_with_actor(state, &wait, reason, Some(actor), now_ms, limit);
}

fn record_end(
    state: &mut RoomState,
    wait: &PlaybackWait,
    reason: WaitEndReason,
    now_ms: i64,
    limit: u32,
) {
    record_end_with_actor(state, wait, reason, None, now_ms, limit);
}

fn record_end_with_actor(
    state: &mut RoomState,
    wait: &PlaybackWait,
    reason: WaitEndReason,
    actor: Option<&str>,
    now_ms: i64,
    limit: u32,
) {
    record(
        state,
        ActionLogDetail::PlaybackWaitEnd(PlaybackWaitEndDetail {
            reason,
            waited_ms: now_ms.saturating_sub(wait.since_ms),
            viewers: wait.viewers.clone(),
            capped: Vec::new(),
        }),
        actor,
        now_ms,
        limit,
    );
}

/// Action-log entry for a wait transition; the system acts with no actor.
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
