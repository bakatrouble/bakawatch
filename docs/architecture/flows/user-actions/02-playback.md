# User actions: playback and the player

Scope: play, pause, seek (slider, keys, gestures, control surface), live seek
preview, rate changes, the buffering wait and its release, SponsorBlock skips
and their cancel/undo, end of media, autoplay recovery, and the purely local
controls (volume, mute, fullscreen, picture-in-picture, subtitle toggle).

All synced actions go over the room WebSocket (`GET /api/ws`). Playlist
mutations moved to REST (see `03-playlist.md`), but playback stayed on the
socket.

The server gate (`crates/realtime/src/room/gate.rs`) classifies:
`playback:play|pause|seek|rate|loop:video`, `sponsorblock:cancel|undo` and
`seek:preview` as `Mutate` → owner/moderator only. `playlist:advance` is
special: `skip` needs the mutation right, `ended` is accepted from any role
and checked again inside the op.

---

## 1. Play / pause from the room, player or embed surface

**Where it starts.**

| Element | File | How |
| --- | --- | --- |
| Big centre play button | `web/src/components/player/skin/SkinCenterControls.vue` / `SkinPlayButton.vue` | click → `togglePausedAction` |
| Control-bar play/pause | `SkinPlayButton.vue` (`aria-label` `Play` / `Pause` / `Replay`) | same |
| Click layer over the video | `web/src/components/player/skin/useSkinGestures.ts` | single left click after a 350 ms double-click window |
| Keyboard `Space` / `k` | `web/src/components/player/skin/useSkinShortcuts.ts` | `doTogglePaused` |
| Touch tap | `web/src/components/player/skin/useSkinGestures.ts` | a single tap toggles controls, not playback; double tap seeks/fullscreen |

**Preconditions.** The controls are hidden or disabled for guests:
`SkinPlayButton` uses `v-show="canControl"` from
`web/src/player/playback-rights.ts` (`providePlaybackRights(canMutate)` in
`Room.vue`); keyboard shortcuts check `canControl`; the click-layer gesture
also only exists while the skin renders. The server re-checks the role.

**Frontend chain.**

1. `togglePausedAction` (`web/src/components/player/skin/usePlayerSkin.ts`) calls `playback.play()` or
   `playback.pause()` on the `@videojs/html` store → the `<video>` /
   `<hlsjs-video>` element changes state.
2. The element fires `play` or `pause`; `VideoJsPlayer` re-emits it;
   `web/src/components/player/room/useRoomPlayerMediaEvents.ts:onPlay` /
   `onPause`:
   - `sync.takeEcho('play'|'pause')` consumes the echo of a room-applied
     action; an echo is not sent back;
   - a pause from an element with no source attached yet, or from an element
     that already `ended`, is not sent (`onPause` guards);
   - otherwise `emit('local-play')` / `emit('local-pause')`.
3. `RoomPlayerArea.vue` forwards `local-play` / `local-pause` to
   `web/src/pages/Room.vue`, which calls
   `useRoomPlayback.sendPlayback('playback:play' | 'playback:pause')`.
4. `useRoomPlayback.sendPlayback` (owner/moderator only, `canSend =
   canMutate`) sends `{type, roomId, currentTimeMs?}`. `Room.vue` passes no
   time for play/pause (`positionMs` is undefined), so the field is omitted.
   `Player.vue` and `Embed.vue` have their own `sendPlayback` with the same
   shape and the same `canMutate` gate.

**Wire.** `playback:play` / `playback:pause`; optional `currentTimeMs` is
advisory and range-checked `0..=86400000`
(`crates/schema/src/shared/playback/command.rs:check_command`).

**Backend chain.**

1. Transport parses `ClientMessage::PlaybackPlay/Pause`, de-dupes the
   `requestId`, and `dispatch_inbound_envelope` calls
   `Router::route`: the `PlaybackToggle` bucket (20-message burst, one cell
   per 250 ms → 4/s sustained) is charged, then the gate; a refusal answers
   `room:error` / `rate_limited` (`retryAfterMs`) or `unauthorized` on the
   sender's socket only.
2. `crates/ws/src/inbound/playback.rs:handle_playback` resolves the room
   (`roomId` or the socket's joined room), then `apply_update` runs
   `backend.update_room` (`room_state_update`, CAS on `revision`, up to 8
   attempts) with `playback::apply_command`.
3. `crates/realtime/src/room/playback/mod.rs:set_paused`:
   - a command that asks for the state the room is already in changes
     nothing (`changed = false`); the sender alone gets the current
     `room:control` so a stale view self-corrects;
   - otherwise `wait::end_for_user` ends the current buffering wait (a play
     waives every waited-on viewer's current stall, a pause cancels it),
     `reanchor` freezes the projected playhead (client time is ignored),
     flips `paused`, bumps `generation` + `structural_revision`, logs
     `playback:unpause` / `playback:pause` with `atMs`.
4. Success fans out **two** room events in order:
   `room:control` (playback shape: `generation`, `position.playback`,
   `updatedAt`, `serverWallNowMs`) and `room:snapshot` (carries the action
   log).

**Store writes.** `room:{id}:state` only (playback block, action log,
generation, revision).

**Resulting UI.**

- Actor: `web/src/stores/room.ts:onControl` drops stale frames (`isStaleControl`),
  stores the playback block, then `applyToPlayer` → `decideSyncAction` →
  `applyActions`. Because the local element already changed, the decision is
  usually empty; the echo guard prevents a second send.
- Other members: `room:control` arrives on their socket → same store path →
  `decideSyncAction` yields `play`/`pause` → applied with `echoKind` set for
  750 ms (`REMOTE_SEEK_LOCKOUT_MS`), so their element's event is not sent.
  `room:snapshot` updates the Logs tab (`Playing from 1:23` /
  `Paused at 1:23`).
- Header badge on Room (`Paused` / `Playing` / `Idle`) follows
  `playback.paused`.

**Errors.** Guest → `room:error` / `unauthorized` (toast
`Unauthorized.`). Too many toggles → `rate_limited` with retry seconds.
Unknown room → `room_not_found` (the page leaves, see
`01-room-entry.md` §12). Store failure/conflict exhaustion → `internal`.

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant SK as SkinPlayButton
    participant VP as VideoJsPlayer
    participant ME as media element
    participant PG as Room.vue
    participant RS as RoomSocket
    participant RT as ws inbound
    participant ST as room state CAS
    participant F as fanout
    U->>SK: click Play
    SK->>VP: togglePausedAction -> playback.play()
    VP->>ME: play()
    ME-->>VP: play event
    VP->>PG: local-play (echo guard passed)
    PG->>RS: playback:play
    RS->>RT: playback:play
    RT->>ST: apply_play -> reanchor + bump
    ST-->>RT: state changed
    RT->>F: room:control then room:snapshot
    F-->>RS: to every member
```

---

## 2. Play / pause from the control surface

**Where it starts.** `web/src/pages/Control.vue` → `ControlPanel.vue`: the
`Play`/`Pause` button and the `−10s` / `+10s` buttons
(`aria-label="back 10 seconds"`, `"forward 10 seconds"`). Buttons are
disabled when `canMutate` is false; the page also shows `View-only`.

**Frontend chain.** `Control.vue:sendPlay` / `sendPause` compute the current
playhead from the room clock (`serverNowEstimateMs` + `expectedTimeSec`, a
500 ms display tick) and send `playback:play` / `playback:pause` with
`currentTimeMs`. `sendSeekBy` sends `playback:seek` with
`targetMs = max(0, current + delta)`.

**Backend and fan-out.** Identical to action 1. The control page has no local
media element, so it has no echo to guard; it only reacts to `room:control`,
which updates the displayed time, rate and paused label.

**Resulting UI.** Every member's player follows; the control page's readout
advances on its own tick.

---

## 3. Seek with the time slider

**Where it starts.** `web/src/components/player/skin/SkinTimeSlider.vue`
(`role="slider"`, `aria-label="Seek"`): pointer down, drag, release. Guests
get no seek: the handlers return early when `usePlaybackRights` is false (the
control still renders).

**Frontend chain.**

1. `onPointerDown` sets `dragging` and the module-level `scrubbing` ref
   (`web/src/player/scrubbing.ts`) and calls `seekToAction` → the media
   element seeks.
2. `onPointerMove` keeps seeking while dragging.
3. The element's `seeking` events reach
   `useRoomPlayerMediaEvents.onSeeking`:
   - `local-seek-progress` at most every 250 ms (`takeSeekProgressSlot`);
   - `seek-preview {active:true, targetMs}` at most every 200 ms
     (`takeSeekPreviewSlot`).
4. `onSeeked`:
   - while `scrubbing` is true, marks the seek pending (`markScrubSeek`);
   - on release `scrubbing` flips false; the watcher in
     `useRoomPlayerMediaEvents` emits one final `local-seek` with the current
     time.
5. `Room.vue`: `@local-seek="sendPlayback('playback:seek', ms)"` and
   `@local-seek-progress="sendPlayback('playback:seek', ms, true)"` →
   `{type:'playback:seek', roomId, targetMs, inProgress?}`.
6. Separately `@seek-preview="sendSeekPreview"` → `{type:'seek:preview',
   roomId, active, targetMs?}`.

**Wire.** `playback:seek` (`targetMs`, optional `inProgress`),
`seek:preview` (`active`, `targetMs` required while active).

**Backend chain.**

- `playback:seek` → `crates/ws/src/inbound/playback.rs` → `apply_seek` /
  `apply_seek_logged` (`crates/realtime/src/room/playback/mod.rs`): the
  target is clamped to the current item's known duration, the anchor is set,
  `server_now_ms` advances monotonically, `generation` and
  `structural_revision` bump, and an action-log entry is written **unless**
  `inProgress: true`. The `PlaybackSeek` bucket is a 600-message burst with
  one cell per 10 ms (100/s sustained), far above the client's ~4/s
  in-progress rate.
- `seek:preview` → `crates/ws/src/inbound/presence_media.rs` →
  `apply_seek_preview` (`crates/realtime/src/room/presence/mod.rs`): sets
  `playback.seekPreview {userId, targetMs, active, updatedAt}` (or clears on
  `active:false`), does **not** move the anchor or bump the revision, and fans
  out `room:control`.

**Store writes.** `room:{id}:state` (anchor, preview record, revision,
action log once per completed scrub).

**Resulting UI.**

- Actor: the playhead follows the drag locally; the room follows through the
  in-progress seeks; the action log gets one entry when the scrub ends.
- Others: `room:control` moves the anchor; each client's
  `decideSyncAction` seeks when the drift crosses the RTT-based threshold.
  The preview text appears over the player: `web/src/stores/room.ts:onControl` →
  `isRemoteSeekActive` → `showSeekPreview`; it clears on an explicit
  `active:false` or 5 s after the last update.
- A remote seek applied by another client sets `remoteSeekPending`, so the
  resulting `seeked` is not echoed back. After the viewer's own final seek,
  `guardSeeks` holds remote seeks for 750 ms so an older room position cannot
  win.

**Errors.** `rate_limited` (too many seek messages) shows the retry toast.
`invalid_payload` for a non-finite/negative/over-one-day target. Guest sends
are refused by the gate if they bypass the disabled UI.

---

## 4. Seek by keyboard, gestures, or centre buttons

These produce the same `playback:seek` path through the element's
`seeking`/`seeked` events; no extra wire message exists.

| Input | File | Result |
| --- | --- | --- |
| `ArrowRight` / `l` / `PageUp` | `web/src/components/player/skin/useSkinShortcuts.ts`, `SkinTimeSlider.vue:onKeyDown` | +10 s (shortcut) or +1 s / +10 s (focused slider) |
| `ArrowLeft` / `j` / `PageDown` | same | −10 s / −1 s / −10 s |
| digits `0`–`9` | `web/src/components/player/skin/useSkinShortcuts.ts:doSeekPercent` | seek to N×10 % |
| `Home` / `End` | shortcuts, slider | 0 / duration |
| centre `−10` / `+10` buttons (coarse pointers) | `SkinCenterControls.vue` | ±10 s |
| touch double tap left / right third | `web/src/components/player/skin/useSkinGestures.ts` | ∓10 s |
| mouse double click | `web/src/components/player/skin/useSkinGestures.ts` | fullscreen (local only) |
| SponsorBlock "Skip segment" | `SkinSponsorSkip.vue` | seek to the segment end (local seek, then the normal seek path) |
| click the chapter label in the time display | `SkinTimeDisplay.vue:seekChapter` | seek to the current chapter's start (normal seek path) |

Keyboard handling is skipped when the event comes from an input, textarea,
select, content-editable element, or a `role="dialog"`, `"slider"`,
`"radiogroup"` container, and when Ctrl/Meta/Alt is held.

---

## 5. Change the playback rate

Two distinct behaviours exist.

**A. Control surface (synced).** `ControlPanel.vue` rate buttons (`0.5×`,
`1×`, `1.25×`, `1.5×`, `2×`; `aria-label="rate <n>"`) → `Control.vue:sendRate`
→ `{type:'playback:rate', roomId, playbackRate}` clamped client-side to
0.25–3. Server: `Router::route` (no bucket) → gate → `apply_rate`
(`crates/realtime/src/room/playback/mod.rs`): freezes the projected playhead into the
anchor, sets `playback_rate`, bumps generation/revision, logs
`playback:rate {playbackRate}`; fans out `room:control` + `room:snapshot`.
Every client then applies the new room rate
(`decideSyncAction` → `set-rate` / the `playback-rate` prop watcher in
`VideoJsPlayer`).

**B. In-room player Speed row (synced for permitted viewers).**
`SkinSettingsMenu.vue` → `selectSpeed` → `selectSpeedAction`
(`usePlayerSkin.ts`). A viewer with playback rights (`canControl`, provided by
`Room.vue`, `Player.vue` and `Embed.vue`) applies the pick to the local element
at once and calls the page's rate sender (`usePlaybackRateSender`, provided by
the same pages): `Room.vue` through `useRoomPlayback.sendRate`, `Player.vue` and
`Embed.vue` through their own `sendRate`. Each sends `roomRateFrame`
(`player/room-speed.ts`, clamped to 0.25–3) as
`{type:'playback:rate', roomId, playbackRate}`, the same wire as A. The room
takes the rate, so every viewer follows it and sync keeps it. Viewers without
playback rights have no Speed row (`v-if="canControl"`), and their Settings
trigger is not visible. A pick with no rate sender (no page provides one) stays
local. SYNC-292.

**The server logs a permitted pick as in A** (`playback:rate {playbackRate}`),
once it accepts the command.

```mermaid
sequenceDiagram
    autonumber
    actor M as Moderator
    participant CP as ControlPanel
    participant CV as Control.vue
    participant RT as ws inbound
    participant ST as room state
    participant F as fanout
    participant P as all players
    M->>CP: click 1.5x
    CP->>CV: rate 1.5
    CV->>RT: playback:rate playbackRate 1.5
    RT->>ST: apply_rate (freeze anchor + bump)
    RT->>F: room:control + room:snapshot
    F-->>P: new rate
    P->>P: set-rate action
```

---

## 6. Video loop

`playback:loop:video` is implemented server-side (`apply_loop_video`, modes
`off`/`once`/`always`, logs `playback:loop`) but **no UI element sends it**:
grep over `web/src` finds only the generated client type and the action-log
label. There is no playlist-loop message either. Recorded as a server-only
capability.

---

## 7. Buffering wait and "Play anyway"

**Where it starts.** A viewer's own `participant:update` heartbeat (automatic,
see `04-presence-and-cursor.md`) reports `loading: true`. The server starts a wait only
for owner/moderator stalls: `crates/realtime/src/room/playback/wait.rs`.

**Backend chain.**

1. `apply_participant_update` stamps `presence.loading_since_ms` on the first
   `loading:true` and leaves it while loading continues.
2. The room ticker (250 ms, `crates/realtime/src/hub/ticker.rs`) calls
   `wait_pending` then `evaluate_wait`: a waited-on viewer loading for
   ≥ `WAIT_THRESHOLD_MS` (500 ms) and not waived pauses the room and fills
   `playback.wait {sinceMs, viewers, capped}`; a stall reaching
   `WAIT_CAP_MS` (30 s) is dropped and named in `playback.stallNotice`. The
   change is persisted through the CAS update and broadcast by the ticker's
   `room:control` (its structural revision moved).
3. A running wait resumes the room when no waited-on viewer is loading any
   more (`end_resumed`: unpause, clear `wait`, set `stallNotice` when someone
   was capped, log `playback:wait:end`). A user play or pause that changes
   the room also ends it (`wait::end_for_user`): play waives every waited-on
   viewer's current stall and logs `released`; pause logs `cancelled`.

**Frontend chain (display).**
`web/src/composables/useBufferingWaitToast.ts` watches
`playback.wait` and shows one in-progress toast `Playback is waiting` with
the viewer names (`waitingText`, `stallNoticeText` from
`web/src/player/buffering-wait.ts`). Owners see every viewer including
themselves and get the `Play anyway` action; everyone else drops their own
id.

**Action.** `Play anyway` → `onRelease` → `sendPlayback('playback:play')`.
The action is only attached for `role === 'owner'`; the message itself is a
normal play command, so the server would accept it from any owner or
moderator. `set_paused` runs `end_for_user` first (waiving the stalls), then
reanchors and unpauses, so the room resumes and the wait is gone.

**Resulting UI.** Everyone sees the toast while the wait is active and a
`Playback resumed` warning toast when a stall notice is emitted; the player
freezes and resumes with the room.

---

## 8. SponsorBlock: automatic skip, Cancel, Undo, manual skip

**Data.** The room snapshot carries `sponsorBlock {enabled, categories}` and
each item's `sponsorSegments`. `web/src/stores/room.ts` stores settings and computes
`sponsorMarks` through `visibleSponsorMarks`; the seekbar draws them
(`SkinTimeSlider.vue`).

**Automatic skip.** The ticker calls
`crates/realtime/src/room/playback/sponsor.rs:evaluate_skip`: when the
projected playhead enters a segment whose category is `skip`, a pending skip
is recorded; after `SKIP_GRACE_MS` (2 s) the room seeks to the segment end,
logs `playback.skip`, and the `room:control` broadcast carries the new position
and `sponsor` state.

**Toasts.** `web/src/composables/useSponsorBlockToasts.ts` watches `sponsor`:
`Skipping <category>…` (no auto-dismiss) with a `Cancel` action while pending;
`Skipped <category>` for 8 s with `Undo` after a skip. Actions are only
attached when `canMutate`. Both send through
`useRoomPlayback.sendSponsorCommand`:
`{type:'sponsorblock:cancel'|'sponsorblock:undo', roomId}`.

**Backend.** `Router::route` → gate (`Mutate`) → `handle_playback` →
`apply_command` → `sponsor::cancel` / `sponsor::undo`:
- cancel records the segment start in `cancelled`, clears the pending skip,
  logs `playback.skip.cancelled`;
- undo seeks back to the last skipped segment's start, clears `last_skip`,
  logs `playback.skip.undone`; a later seek before the segment clears the
  cancellation, so it is skipped again on the next pass.
Both bump generation/revision and fan out `room:control` + `room:snapshot`.
The first `sponsor` view only primes the toast tracker, so joining does not
replay an old skip.

**Manual "Skip segment".** `SkinSponsorSkip.vue` (only for viewers with
playback rights) seeks locally to the segment end; the normal seek path sends
`playback:seek`. It is not a SponsorBlock command.

**Errors.** Guest/unauthorized, `rate_limited` (no bucket for sponsor
commands; only the general gate applies), `invalid_payload` for a malformed
shape, `room_not_found`.

---

## 9. End of media: advance or stop

**Where it starts.** The media element's `ended` event →
`useRoomPlayerMediaEvents.onEnded` (HTML path) or
`YoutubeIframePlayer.onStateChange` (iframe path).

**Frontend chain.**

- `advanceOnEnded` is the current item's id when the playlist has a next
  item (`web/src/stores/room.ts:advanceOnEndedId` → `web/src/player/advance.ts`):
  emit `local-ended(id)` → `Room.vue:sendAdvanceEnded` →
  `{type:'playlist:advance', roomId, itemId, reason:'ended'}`. This sender is
  **not** `canMutate`-gated: any joined viewer with a seen snapshot may report
  the end (`useRoomPlayback.sendAdvanceEnded`). Player / Embed omit the
  `advance-on-ended` prop, so they never advance the queue.
- No next item: emit `local-seek(duration)` then `local-pause`, i.e. the
  normal seek + pause path, which stops the room at the end.

**Backend chain.** `crates/realtime/src/room/gate.rs:authorize_advance`
allows `ended` for every role; `crates/realtime/src/playlist/advance.rs:advance`
then:
- no-op when `itemId` is not the current head, or the playlist has fewer than
  two items (no removal, no revision bump, no log);
- `skip` requires `can_mutate`;
- `ended` requires the server's own projection to be within
  `ENDED_TOLERANCE_MS` (1.5 s) of the item's known duration; with an unknown
  duration only a caller with mutate rights is accepted;
- otherwise removes the head, unpauses, resets the timeline to 0 (clears
  SponsorBlock state and pointers), logs `playlist.advance
  {itemId, reason}`, and bumps the structural revision.

`handle_playlist` then fans out `room:snapshot` to the room.

**Resulting UI.** The next item becomes the head on every client (playlist
`currentItem` is `items[0]`), the player remounts/switches source, and the
room plays from 0. The Logs tab shows `Finished; next item started`. A
rejected/ignored report changes nothing and shows no error for the no-op
cases; an unauthorized `ended` (early/unknown duration) answers
`room:error` / `unauthorized` on the reporter's socket.

---

## 10. Autoplay blocked

**Where it starts.** The browser rejects a muted autoplay; the player emits
`autoplay-blocked` (`useVideoJsControls`), and `RoomPlayer.vue` shows the
`Click to play` button.

**Frontend chain.** Click → `useRoomPlayerMediaEvents.resumeFromPrompt`:
`volume.apply()` (saved device volume/mute), `sync.markEcho('play')`, then
`handle.play()`. No message is sent: the play is the echo of a room action,
and the room already believes it is playing.

**Resulting UI.** Playback starts; the `play` event is swallowed by the echo
guard; presence is nudged through `presence-change`.

---

## 11. Local-only controls

These never reach the server:

| Control | File | Effect |
| --- | --- | --- |
| Mute button | `SkinVolumeControl.vue` | `toggleMutedAction`; saved to `bakawatch.playerMuted` |
| Hover volume popover / drag / arrow keys | `SkinVolumeControl.vue` | `setVolumeAction`; saved to `bakawatch.playerVolume` |
| `m`, `ArrowUp/Down` | `web/src/components/player/skin/useSkinShortcuts.ts` | mute / ±5 % volume |
| `f`, double click, touch double tap centre | shortcuts, gestures | fullscreen |
| `i`, top-bar PiP button | shortcuts, `SkinTopControls.vue` | picture-in-picture |
| Top-bar cast button | `SkinTopControls.vue` | `promptRemotePlayback()` (browser cast picker) |
| `c`, captions button | shortcuts, `SkinCaptionsButton.vue` | toggles the local track **and** reports a caption pick (see `04-presence-and-cursor.md`) |
| Time-display clock click | `SkinTimeDisplay.vue` | toggles elapsed / remaining time formatting only |
| Caption/subtitle style dialog | `SkinSubtitleStyleDialog.vue` | local CSS variables (`web/src/player/subtitle-style.ts`): font, size, text/background colour, background opacity, alignment, reset |
| Player error overlay dismiss | `SkinOverlays.vue` | dismisses the engine's error dialog locally |
| Ambience / panel layout | `SettingsDialog.vue` → `web/src/stores/device-prefs.ts` | localStorage only |

`usePlayerVolume` applies the saved volume/mute on every `loadstart` and
`ready`, and listens to the element's `volumechange` to save user changes;
automatic mutes (the autoplay retry) are excluded through
`web/src/player/automatic-mute.ts`.

---

## 12. Error and refusal summary for playback

| Cause | Where | Wire | UI |
| --- | --- | --- | --- |
| Guest sends a synced command | `gate::authorize` | `room:error unauthorized` | toast `Unauthorized.` |
| Bucket empty | `Router::route` | `room:error rate_limited retryAfterMs` | `Too many actions; slow down a moment. Try again in Ns.` |
| Bad range/shape | handler decode | `room:error invalid_payload` | `Invalid payload.` |
| Room gone | `update_room` | `room:error room_not_found` | toast + leave page |
| CAS exhausted / store error | `room_state_update` | `room:error internal` | `Internal.` |
| Seek to an absurd position | `check_command` / clamp | nack or clamp to duration | none / clamped |
