# room/playback and room/presence — playback, buffering wait, SponsorBlock, presence

Files:

| File | Lines |
| --- | --- |
| `crates/realtime/src/room/playback/mod.rs` | 350 |
| `crates/realtime/src/room/playback/wait.rs` | 237 |
| `crates/realtime/src/room/playback/sponsor.rs` | 268 |
| `crates/realtime/src/room/presence/mod.rs` | 215 |
| `crates/realtime/src/room/presence/cursor.rs` | 59 |

All five are pure over `RoomState`: no store, no fan-out, no spawned work. The
transport persists (CAS on live) and publishes; the room ticker evaluates the
wait and the sponsor skip.

Shared schema types: `PlaybackCommand`, `RoomControlMessage`,
`ParticipantUpdateMessage`, `SeekPreviewMessage`, `CursorPointMessage`,
`ViewerMediaPreferencesMessage` (`bakawatch_schema::shared`), `RoomState`,
`PlaylistItem`, `LoopMode`, `ActionLogEntry`, `SeekPreview`, `CursorPointer`,
`PlaybackWait`, `StallNotice`, `PendingSkip`, `SkipRecord`, `SponsorPlayback`,
`SponsorSegment`, `SKIP_GRACE_MS` (`bakawatch_schema::room`).

---

## room/playback/mod.rs — play / pause / seek / rate / loop

Semantics documented in the module and enforced by code:

- play/pause reanchor from the projected playhead; the client's
  `currentTimeMs` is advisory and only logged (trusting it caused cross-peer
  seek storms).
- seeks clamp to the head item's duration when known; `serverNowMs` never
  moves backwards.
- every effective success bumps `generation` and `structural_revision` and
  appends one action-log entry.
- a play/pause for the state the room is already in changes nothing.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `projected_ms` | `fn projected_ms(state: &RoomState, now_ms: i64) -> f64` | Paused: the anchor. Playing: `anchor + elapsed × rate`, capped at the head item's known duration. Unknown duration: uncapped. |
| `next_server_now_ms` (private) | `fn next_server_now_ms(previous: i64, now_ms: i64) -> i64` | `max(previous + 1, now)` — monotonic. |
| `item_duration_ms` | `pub(crate) fn item_duration_ms(item: &PlaylistItem) -> Option<i64>` | `item.duration_ms()`; shared with `playlist::advance`. |
| `bump` (private) | `fn bump(state: &mut RoomState, now_ms: i64)` | `generation += 1`, `structural_revision += 1` (saturating), `updated_at`. Reused by `wait` and `sponsor`. |
| `log` (private) | `fn log(state, action, actor_id, now_ms, detail: Value, limit: u32)` | Appends one action-log entry through `append_with_limit`. |
| `reanchor` (private) | `fn reanchor(state, now_ms) -> i64` | Freezes the projection into `timeline_anchor_ms`, restarts the server clock, returns the frozen ms. Reused by `wait`. |
| `set_paused` (private) | `fn set_paused(state, paused, client_ms, actor, now_ms, limit) -> bool` | No-op when already in that state (no reanchor, no bump, no log, wait untouched). Otherwise `wait::end_for_user`, reanchor, flip `paused`, bump, log `playback:pause`/`playback:unpause` with `{atMs, clientCurrentTimeMs?}`. Returns whether it moved. |
| `apply_play` | `fn apply_play(state, client_ms: Option<f64>, actor: &str, now_ms, limit: u32) -> bool` | `set_paused(false, ...)`. |
| `apply_pause` | `fn apply_pause(state, client_ms, actor: &str, now_ms, limit) -> bool` | `set_paused(true, ...)`. |
| `apply_seek` | `fn apply_seek(state, target_ms: f64, actor, now_ms, limit)` | `apply_seek_logged(..., log_entry = true)`. |
| `apply_seek_logged` | `fn apply_seek_logged(state, target_ms: f64, actor, now_ms, limit, log_entry: bool)` | Floors the target and clamps it to the head item's duration when known. It does **not** clamp a negative target itself; the schema decode (`check_target_ms`, `0..=MAX_POSITION_MS`) rejects negatives before this layer. Sets the anchor, the monotonic clock, bumps, and logs `playback:seek` `{fromMs, toMs}` only when `log_entry`. `false` is used for in-progress scrub reports and system seeks. |
| `apply_rate` | `fn apply_rate(state, rate: f64, actor, now_ms, limit)` | Freezes the projection into the anchor, restarts the clock, stores the rate, bumps, logs `playback:rate` `{playbackRate}`. |
| `set_video_loop` (private) | `fn set_video_loop(state, mode: LoopMode, actor, now_ms, limit)` | Replaces `video_loop`, always bumps; logs `playback:loop` `{scope:"video", previousMode, nextMode, enabled}` only on a real change. |
| `apply_loop_video` | `fn apply_loop_video(state, mode, actor, now_ms, limit)` | `set_video_loop`. |
| `apply_command` | `fn apply_command(state, cmd: &PlaybackCommand, actor, now_ms, limit) -> bool` | Dispatch: `Play`/`Pause` return whether the state moved; `Seek` uses `log_entry = msg.in_progress != Some(true)` and returns `true`; `Rate`, `LoopVideo` return `true`; `SponsorCancel`/`SponsorUndo` call `sponsor::cancel`/`undo` and return `true`. Infallible: `decode_command` (schema) validated shape and ranges. |
| `control_event` | `fn control_event(state: &RoomState, server_wall_now_ms: i64) -> Value` | `room:control` payload through `RoomControlMessage::playback`: generation, playback state, current index, update time, publish wall clock (never the playback timeline stamp). `Value::Null` on a serialization failure. |
| `mod sponsor`, `mod wait` | — | Submodules below. |

Reads no config; the caller passes `limit` (the configured action-log cap).

---

## room/playback/wait.rs — buffering wait

A waited-on viewer (owner or moderator) whose presence reports `loading` for at
least `WAIT_THRESHOLD_MS` pauses the room for everyone. The wait ends when none
of the held viewers is loading; playback then resumes if the wait paused it. A
stall reaching `WAIT_CAP_MS` stops being waited on and is named in
`stallNotice`. Guests never start a wait.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `WAIT_THRESHOLD_MS` | `pub const i64 = 500` | Stall age before the room waits. |
| `WAIT_CAP_MS` | `pub const i64 = 30_000` | Longest wait for one stall; past it the viewer is dropped from the wait and named in the notice. |
| `waited_on` (private) | `fn waited_on(role: Role) -> bool` | Owner or moderator. |
| `stall_start` (private) | `fn stall_start(participant: &Participant) -> Option<i64>` | `loading_since_ms` when the role is waited-on, `presence.loading` is true and the stamp is non-zero. |
| `wait_pending` | `fn wait_pending(state: &RoomState) -> bool` | A wait is active, or a waited-on viewer reports a stall. The ticker uses it to skip a write. |
| `evaluate_wait` | `fn evaluate_wait(state: &mut RoomState, now_ms: i64, limit: u32) -> bool` | Returns whether the state moved. Prunes `waived` entries whose viewer stopped loading (or re-stalled at a new stamp). If a wait exists and the room is not paused, the wait is void: cleared, `playback:wait:end` with reason `cancelled`. Collects `ready` (age ≥ threshold, not waived for this stall) and `expired` (age ≥ cap), both sorted. No wait → `start`; wait → `update`. |
| `start` (private) | `fn start(state, ready: Vec<String>, now_ms, limit) -> bool` | Nothing when `ready` is empty or the room is paused. Otherwise reanchor, pause, `PlaybackWait {since_ms, viewers: ready, capped: []}`, bump, `info!` log, action entry `playback:wait:start` `{viewers, itemId}`. |
| `update` (private) | `fn update(state, wait, ready, expired, now_ms, limit) -> bool` | Adds expired held viewers to `capped` (sorted); when `ready` is empty calls `end_resumed`; when `ready`/`capped` are unchanged returns `false`; otherwise stores the refreshed wait and bumps. |
| `end_resumed` (private) | `fn end_resumed(state, wait, capped, now_ms, limit)` | Reanchor, unpause, clear the wait, stamp `stall_notice` when anything was capped, bump, log `playback:wait:end` with `{reason: resumed|capped, waitedMs, capped}`. |
| `end_for_user` | `pub(super) fn end_for_user(state, playing: bool, actor, now_ms, limit)` | Called by `set_paused` before the play/pause applies. Takes the wait; on a play (`playing = true`) waives each held viewer's current stall until it ends (their episodes are not re-held); on a pause the wait is cancelled. Logs `playback:wait:end` with reason `released` / `cancelled` and the actor. |
| `record_end`, `record_end_with_actor`, `record` (private) | log helpers | `playback:wait:end` entries with `{reason, waitedMs, viewers}`; the system acts with no actor. |

State machine:

```mermaid
stateDiagram-v2
  [*] --> Playing
  Playing --> Playing: no waited-on stall
  Playing --> Waiting: stall age >= 500 ms and room playing
  Waiting --> Waiting: held set or capped set changed
  Waiting --> Playing: no held viewer loading (reason resumed or capped)
  Waiting --> Released: user play (waive current stalls)
  Waiting --> Cancelled: user pause, or room unpaused outside the rules
  Released --> Playing: waived stall ends
  Cancelled --> Playing
  Playing --> [*]: room empty / ticker exits
```

Notes:
- `waived` is a map `userId → stall start`; it only suppresses the current
  episode. `evaluate_wait` retains entries that still match the live stall.
- `stall_notice` is only stamped when a stall was capped, and is not cleared
  here (the client/ticker surface decides when it is consumed; unclear where it
  is cleared).

---

## room/playback/sponsor.rs — SponsorBlock skips

The server skips, so every member lands on the same frame. When the projected
playhead enters a segment whose category the room skips, a pending skip is
recorded; after `SKIP_GRACE_MS` (2 s, schema constant) the room seeks to the
segment end and logs `playback.skip`. Owner/moderator may cancel during the
grace (that segment instance plays through) or undo the last skip (seek back to
the segment start). A seek back before a cancelled segment clears the
cancellation. A segment that runs to the item end seeks to the duration; the
clients' `ended` report then advances.

Depends on `super::{apply_seek_logged, bump, projected_ms}`,
`crate::room::actionlog::append_with_limit`, `num_traits::ToPrimitive`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `sponsor_pending` | `fn sponsor_pending(state: &RoomState) -> bool` | Settings enabled and the head item has segments. Ticker gate. |
| `bounds` (private) | `fn bounds(&SponsorSegment) -> (i64, i64)` | Start/end ms; unconvertible → `i64::MAX`. |
| `whole_ms` (private) | `fn whole_ms(f64) -> i64` | Clamped floor; unconvertible → `i64::MAX`. |
| `ms_as_f64` (private) | `fn ms_as_f64(i64) -> f64` | `0.0` when unconvertible. |
| `empty` (private) | `fn empty(item_id) -> SponsorPlayback` | Fresh state for the item. |
| `record` (private) | log helper | Appends one action entry. |
| `store` (private) | `fn store(state, sponsor: SponsorPlayback)` | Writes `playback.sponsor`; sets `None` when pending/cancelled/last_skip are all empty, so rooms without activity serialize as before. |
| `current` (private) | `fn current(state, item_id) -> SponsorPlayback` | Item's sponsor state, reset when the item changed. |
| `active_skip` (private) | `fn active_skip(state, sponsor, playhead) -> Option<(i64, i64, String)>` | First segment containing the playhead that the room skips and has not cancelled. |
| `evaluate_skip` | `fn evaluate_skip(state: &mut RoomState, now_ms, limit: u32) -> bool` | Returns whether `playback.sponsor` changed. Drops cancellations behind the playhead; paused → no active segment (a pending skip is dropped and bumped). New segment → set `PendingSkip {start_ms, end_ms, category, since_ms}`, bump. Same segment past the grace → take the pending skip, `apply_seek_logged(end)` without a log entry, append `playback.skip` `{category, startMs, fromMs, toMs}`, set `last_skip`. Always re-stores the sponsor block. |
| `cancel` | `fn cancel(state, actor: &str, now_ms, limit)` | Owner/moderator action (gated in the router). Takes the pending skip, records its `start_ms` in `cancelled`, bumps, logs `playback.skip.cancelled` `{category, startMs, endMs}`. No pending skip → no change. |
| `undo` | `fn undo(state, actor, now_ms, limit)` | Takes `last_skip`, records its start in `cancelled`, seeks back to the start (unlogged), logs `playback.skip.undone` `{category, fromMs, toMs}`. No last skip → no change. |

State machine:

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> Pending: playhead enters a skipped segment
  Pending --> Idle: playhead leaves the segment
  Pending --> Skipped: grace 2 s elapsed
  Pending --> Cancelled: owner/moderator cancel
  Skipped --> Idle: last skip recorded
  Skipped --> Undone: owner/moderator undo
  Cancelled --> Idle: plays through
  Undone --> Idle: seeks back to segment start
  Cancelled --> Pending: seek back before the segment
```

Note: `Skipped → Undone` is not a stored state; `undo` acts on `last_skip` and
then the item is `cancelled` at the segment start. `evaluate_skip` clears the
cancellation when the playhead is behind it.

---

## room/presence/mod.rs — presence, seek preview, viewer preferences

Purpose: pure `apply_*` mutations for the presence heartbeat, the live seek
indicator, and per-viewer per-item media preferences. Failures nack
`invalid_payload` (unknown room is handled at the call site).

Depends on `bakawatch_schema::{room, shared}`.

Constants:

| Item | Value | Notes |
| --- | --- | --- |
| `MAX_VIEWER_PREFERENCES` | 50 | Per-viewer item cap; oldest `updatedAt` evicted first. |
| `MAX_ERROR_LEN` | 300 | Client error text cap (mirrors `errorMessageSchema`). |
| `MAX_ID_LEN` | 128 | Preference/item id cap. |
| `CURSOR_POINT_TTL_MS` | re-export from `cursor` | 3000 ms. |

Types/functions:

| Item | Signature | Behaviour |
| --- | --- | --- |
| `PresenceError` | `enum { InvalidPayload }` | The only presence failure. |
| `bounded_id` (private) | `fn bounded_id(&str) -> Result<String, PresenceError>` | Trim; non-empty and at most 128 bytes (`str::len`, not chars). |
| `apply_participant_update` | `fn apply_participant_update(state, user_id, msg: &ParticipantUpdateMessage, now_ms) -> Result<(), PresenceError>` | Sender must be a participant. Patches `paused`, `loading` (a stall is timed from the first `loading: true`; repeated `true` keeps the original start; `false` zeroes `loading_since_ms`), `currentTimeMs` (finite, `>= 0`), `error` (null/empty clears, >300 chars rejects). Stamps presence and room `updated_at`. |
| `apply_seek_preview` | `fn apply_seek_preview(state, user_id, msg: &SeekPreviewMessage, now_ms) -> Result<(), PresenceError>` | Sender must be a participant. `active: false` clears `playback.seek_preview`; `active: true` needs a finite `targetMs` in `0..=MAX_POSITION_MS` (from schema) and stores `SeekPreview {user_id, target_ms, active, updated_at}`. The playback anchor never moves. |
| `apply_viewer_preferences` | `fn apply_viewer_preferences(state, user_id, msg: &ViewerMediaPreferencesMessage, now_ms) -> Result<(), PresenceError>` | `itemId` must be bounded and exist in the playlist. Stream/text/audio ids are each tri-state (absent = keep, `null` = clear, value = set bounded); at least one key required. Stamps `updated_at` strictly increasing per viewer (`max(now, newest + 1)`) so eviction cannot drop the newest entry; evicts oldest until ≤ 50. |
| `presence_entry` | `fn presence_entry(user_id: &str, state: &RoomState) -> Option<PresenceEntry>` | Typed `presence:batch` entry: user id, role, username, `connected_at`, cloned presence. `None` for a non-participant. |

Side effects: state only. No fan-out here; callers publish `presence:batch` or
`room:control`.

---

## room/presence/cursor.rs — shared pointers

One ephemeral marker per viewer, kept in `playback.pointers`. Several viewers
may hold one at once. Never moves the anchor, never bumps the revision.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `CURSOR_POINT_TTL_MS` | `pub const i64 = 3_000` | A marker not refreshed within this window is dropped. |
| `apply_cursor_point` | `fn apply_cursor_point(state, user_id, msg: &CursorPointMessage, now_ms) -> Result<(), PresenceError>` | Sender must be a participant. `active: true` requires finite `x`/`y` in `0..=1` and sets the sender's marker; `active: false` clears only the sender's marker. Either way stale pointers of other viewers are pruned. Stamps `updated_at`. |
| `prune_stale` (private) | `fn prune_stale(&mut HashMap<String, CursorPointer>, now_ms)` | Retains markers younger than or equal to the TTL. |
| `in_unit_range` (private) | `fn in_unit_range(f64) -> bool` | Finite and in `0.0..=1.0`. |
