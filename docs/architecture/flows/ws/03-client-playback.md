# Client → server: playback and SponsorBlock

Sources: `crates/schema/src/shared/playback/command.rs`,
`crates/schema/src/ws/client/mod.rs`, `crates/schema/src/ws/client/message.rs`,
`crates/ws/src/inbound/playback.rs`,
`crates/realtime/src/room/playback/{mod,sponsor,wait}.rs`,
`crates/realtime/src/room/gate.rs`,
`crates/realtime/src/dispatch/router/mod.rs`,
`web/src/composables/useRoomPlayback.ts`,
`web/src/stores/room.ts`, `web/src/composables/useSponsorBlockToasts.ts`.

Seven message types share one path. All are `OpClass::Mutate`
(owner or moderator; `crates/realtime/src/room/gate.rs`), the router maps them
to `RouteOutcome::Playback(PlaybackOp)`, and
`crates/ws/src/inbound/playback.rs::handle_playback` runs them.

## Shared handler chain

```mermaid
sequenceDiagram
    participant C as Client
    participant R as "dispatch::router::Router"
    participant H as "inbound::playback::handle_playback"
    participant B as "hub::backend::RoomBackend"
    participant P as "room::playback"
    participant F as "Fanout"
    C->>R: playback:* / sponsorblock:*
    R->>R: bucket (seek / toggle) then gate::authorize
    R->>H: RouteOutcome::Playback(op)
    H->>H: room = envelope slug or joined room
    H->>B: update_room(room, apply)
    B->>P: playback_command_from_message + apply_command
    P-->>B: changed?
    B-->>H: saved state + changed
    alt changed
        H->>F: room:control (playback) to room
        H->>F: room:snapshot to room
    else unchanged
        H-->>C: room:control (playback) to sender only
    end
```

Step by step (`handle_playback`, `crates/ws/src/inbound/playback.rs`):

1. `command_room(sock, msg)` — envelope `roomId` else the socket's joined
   room; `None` → `room:error` / `invalid_payload`.
2. `actor = sock.user_id` (empty string when unset; post-gate sockets always
   have one).
3. `apply_update` → `backend.update_room(room, |state| …)`:
   - `playback_command_from_message(msg)` (`crates/schema/src/ws/client/mod.rs`)
     maps the typed variant to a `PlaybackCommand` and runs `check_command`
     range checks. A range failure is `Err("invalid_payload")`, which the CAS
     loop turns into `RoomStateUpdateError::Mutate` before any write.
   - `playback::apply_command(state, &cmd, actor, now, room_action_log_limit)`
     returns whether the room changed.
4. Error mapping: `Mutate(_)` → `invalid_payload`, `NotFound` →
   `room_not_found`, everything else → `internal`; the error goes to the
   sender only.
5. `changed == false` → `room:control` (playback shape) sent to the sender
   only, so a stale view self-corrects.
6. `changed == true` → `FanoutEvent::room` with `playback::control_event` and
   then `build_snapshot_value`, both to the whole room. The sender sees its
   own state through those frames, never through a direct ack.

Store writes: one `room_state_update` (CAS). Successful mutations bump
`generation` and `structural_revision`, stamp `updatedAt`, append one action
log entry capped at `REALTIME__ROOM_ACTION_LOG_LIMIT`
(`bump`, `log` in `crates/realtime/src/room/playback/mod.rs`,
`append_with_limit` in `crates/realtime/src/room/actionlog.rs`).

The `room:control` playback shape is
`{type, roomId, payload: {generation, position: {playback}, updatedAt,
serverWallNowMs}}` (`RoomPlaybackPayload`,
`crates/schema/src/shared/room/snapshot.rs`). It carries no
`structuralRevision`, so a playback frame never resets the client's
structure clock; the accompanying snapshot does.

## `playback:play`

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"playback:play"` | discriminator |
| `requestId`, `roomId`, `sourceUserId` | strings | envelope |
| `currentTimeMs` | number? | advisory client playhead, `0..=86_400_000`; only logged |

- Hops: `inbound/playback.rs::handle_playback` → `room/playback/mod.rs::apply_command` → `apply_play` → `set_paused`.
- Bucket: `playback_toggle` (shared with `playback:pause`), 20 cells, 1 per
  250 ms.
- Gate: mutate.
- Validation: `check_current_time_ms` — finite, `>= 0`, `<= MAX_POSITION_MS`
  (86 400 000).
- Mutation: `apply_play` → `set_paused(state, false, …)`:
  - already playing → returns `false` (no reanchor, no bump, no log, no wait
    change);
  - else `wait::end_for_user(state, playing = true, …)` (releases a buffering
    wait and waives the current stalls), `reanchor` (freeze the projected
    playhead into `timelineAnchorMs`, advance `serverNowMs` monotonically),
    `paused = false`, bump, log action `playback:unpause` with
    `{atMs, clientCurrentTimeMs?}`.
- Result: on change, `room:control` + `room:snapshot` to the room; otherwise
  `room:control` to the sender only.
- Errors: `invalid_payload`, `unauthorized`, `rate_limited` (`retryAfterMs`),
  `room_not_found`, `internal`.
- Web: `useRoomPlayback.sendPlayback('playback:play', positionMs)` — gated on
  `canSend()` (owner/moderator), sends `currentTimeMs`. The store applies the
  resulting `room:control` through `toRoomPlayback` + `decideSyncAction` →
  `player.applyActions`.

## `playback:pause`

Same as `playback:play` with `apply_pause` → `set_paused(state, true, …)`:

- already paused → `false` (no-op);
- else ends the wait with `playing = false` (reason `cancelled`), reanchors,
  sets `paused = true`, bumps, logs `playback:pause`.

Hops: `handle_playback` → `apply_command` → `apply_pause` → `set_paused`.
Same bucket, gate, validation, outputs and errors. Web sender:
`sendPlayback('playback:pause', positionMs)`.

## `playback:seek`

| Field | Type | Meaning |
| --- | --- | --- |
| `targetMs` | number | required, `0..=86_400_000` |
| `inProgress` | bool? | `true` marks a scrub report: the position moves, no action-log entry |

- Hops: `handle_playback` → `apply_command` → `apply_seek_logged`.
- Bucket: `playback_seek`, 600 cells, 1 per 10 ms.
- Validation: `check_target_ms`; out of range or non-finite →
  `invalid_payload`.
- Mutation: `apply_seek_logged(state, target, actor, now, limit, log_entry =
  in_progress != Some(true))`:
  - `from` = projected playhead; `to` = `floor(target)`, clamped to the current
    item's known duration (`PlaylistItem::duration_ms`, `durationSeconds`
    preferred over `durationMs`);
  - anchor := `to`, `serverNowMs` monotonic, bump;
  - when `log_entry`, append `playback:seek` with `{fromMs, toMs}`.
- Always returns `true` and always bumps generation/revision, so even a seek to
  the same position publishes `room:control` and `room:snapshot` to the room.
- Web: `sendPlayback('playback:seek', ms, inProgress)`; the player sends
  throttled `inProgress` reports during a scrub and one final seek on release.

## `playback:rate`

| Field | Type | Meaning |
| --- | --- | --- |
| `playbackRate` | number | `0.25..=3.0`, rejected outside, never clamped |

- Hops: `handle_playback` → `apply_command` → `apply_rate`.
- Bucket: none.
- Validation: `check_rate` — finite, within `MIN_PLAYBACK_RATE` /
  `MAX_PLAYBACK_RATE`.
- Mutation (`apply_rate`): freeze the projected playhead into the anchor, bump
  `serverNowMs`, set `playbackRate`, bump generation/revision, log
  `playback:rate` with `{playbackRate}`.
- Always publishes `room:control` + `room:snapshot`.
- Web: `web/src/pages/Control.vue` sends it (`sendRate`, clamped client-side
  to `0.25..=3` before sending, gated on `canMutate`). The room store exposes
  `roomRate` from the playback block; the player applies it through the sync
  decision.

## `playback:loop:video`

| Field | Type | Meaning |
| --- | --- | --- |
| `mode` | `"off"` \| `"once"` \| `"always"` | serde enforces the spelling |

- Hops: `handle_playback` → `apply_command` → `apply_loop_video` → `set_video_loop`.
- Bucket: none.
- Mutation (`set_video_loop`): replace `playback.videoLoop`, bump
  generation/revision; log `playback:loop` with
  `{scope: "video", previousMode, nextMode, enabled}` only when the mode
  changed.
- Returns `true` regardless, so the room always gets `room:control` +
  `room:snapshot`, even for a repeated mode.
- Web: no sender in the web app (nothing sends this type); the playback block
  is read for the current loop mode only.

## `sponsorblock:cancel`

| Field | Type |
| --- | --- |
| envelope only | — |

- Hops: `handle_playback` → `apply_command` → `sponsor::cancel`.
- Bucket: none. Gate: mutate.
- Mutation (`sponsor::cancel`): takes the pending skip of the current item; if
  there is none it returns without touching state. Otherwise the segment start
  is appended to `cancelled`, the state is bumped, and `playback.skip.cancelled`
  is logged with `{category, startMs, endMs}`.
- `apply_command` returns `true` unconditionally, so a cancel with nothing
  pending still results in `room:control` + `room:snapshot` being published
  (with an unchanged state; the CAS write itself is skipped).
- The pending skip is created by the room ticker, not by a client message:
  `evaluate_skip` (`crates/realtime/src/room/playback/sponsor.rs`) records a
  `PendingSkip` when the projected playhead enters a segment the room's
  settings skip, then seeks to the segment end after `SKIP_GRACE_MS`. The
  pending/skip state rides `room:control` as `playback.sponsor`.
- Web: `useSponsorBlockToasts` shows the "Skipping …" toast with a Cancel
  action for owner/moderator; `sendSponsorCommand('sponsorblock:cancel')`.

## `sponsorblock:undo`

- Hops: `handle_playback` → `apply_command` → `sponsor::undo`.
- Bucket: none. Gate: mutate.
- Mutation (`sponsor::undo`): takes `lastSkip`; none → return. Otherwise the
  start is cancelled, the room seeks back to the segment start
  (`apply_seek_logged` without a log entry), and `playback.skip.undone` is
  logged with `{category, fromMs, toMs}`.
- Same unconditional publish as cancel.
- Web: the "Skipped …" toast (8 s) with an Undo action →
  `sendSponsorCommand('sponsorblock:undo')`.
