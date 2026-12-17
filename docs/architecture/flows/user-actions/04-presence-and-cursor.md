# User actions: presence, shared pointer, viewer media choices

Scope: the automatic presence heartbeat, the viewers strip, the shared pointer
on the video, and the per-viewer stream / caption / audio choices.

All three go over the room WebSocket. Presence comes from the room page and
is sent for every joined member; the player/embed/control surfaces do not send
it. The pointer is open to guests; media preferences are owner/co-host only.

---

## 1. Presence heartbeat (automatic)

**Where it starts.** Nothing is clicked. `web/app/pages/Room.vue` creates
`usePresenceReporter` and calls `reporter.reportNow()` on the player's
`presence-change` events (play, pause, seek, buffering, error, ended,
autoplay blocked, and the periodic sync tick). The reporter also polls every
500 ms. Only the room page mounts it; `/room/:id/player`, `/embed`, and
`/control` never send `participant:update`.

**Preconditions.** `isJoined` = socket open **and** the first
`room:snapshot` seen; `canSend` is hard-coded to `true` in `Room.vue`
("every joined viewer reports its own presence"), and the server does not
gate `participant:update`. With no player (nothing queued) the reporter sends
`IDLE_PRESENCE {paused:true, loading:false, error:null,
currentTimeMs:0}`, so an idle viewer still appears.

**Frontend chain.** `web/app/composables/usePresenceReporter.ts`:

- reads `{paused, loading, error, currentTimeMs}` from
  `player.getPresenceState()` (`useRoomPlayerSync.presenceStateOf`);
- sends when any of: first send, room id changed, `paused` or `loading`
  flipped, `error` changed, `currentTimeMs` drifted ≥ 750 ms, or 2000 ms
  passed since the last send;
- sends `{type:'participant:update', roomId, paused, loading, error,
  currentTimeMs}`.

**Wire.** `participant:update` (all fields optional; `error:null` and `""`
clear the error; `currentTimeMs` must be finite and ≥ 0).

**Backend chain.**

1. Router: `op_class_for("participant:update")` is `None`, so the gate lets
   every role through; the `ParticipantUpdate` bucket (30-message burst, one
   cell per 500 ms → 2/s sustained) runs first.
2. `crates/ws/src/inbound/presence_media.rs:handle_participant_update` →
   `backend.update_room` → `crates/schema/src/room/rules/presence/mod.rs:
   apply_participant_update`:
   - patches only the provided fields on the sender's participant entry;
   - `loading:true` stamps `loading_since_ms` on the first heartbeat of a
     stall and keeps it while loading continues; `loading:false` zeroes it;
   - caps `error` at 300 chars; unknown sender (no participant row) →
     `invalid_payload`.
3. On success the handler publishes `presence:batch` immediately with
   `presence_entries(room)`; the room ticker also emits the batch every
   250 ms (`crates/realtime/src/hub/ticker.rs`, `should_emit_presence_batch`).

`presence_entries` sorts by `connected_at` then id, so the strip keeps join
order.

**Store writes.** `room:{id}:state` participant presence fields
(`paused`, `loading`, `loading_since_ms`, `error`, `currentTime_ms`,
`updated_at`) — a write per heartbeat, so this is a steady write load while a
video plays (the reporter resends as the playhead drifts). The CAS loop sees
them.

**Resulting UI.**

- Others: `web/app/stores/room-control.ts:onPresence` stores the entries; `useRoomFeed`
  exposes `presenceUsers` (built by `stores/room-presence.ts:
  buildPresenceUsers`, merging the snapshot's participant names/roles).
  `RoomPresence.vue` shows the count and one row per viewer. A row whose last
  update is older than 10 s is dimmed (`opacity-50`); older than 60 s it is
  hidden entirely. Each row may show the viewer's own clock line
  (`presenceLine`). A hidden/background tab has its timers throttled by the
  browser, so it stops sending and its row ages out this way.
- Actor: same strip; no direct feedback.
- The same entries feed the buffering-wait logic (owner/co-host
  `loading` → wait, see `02-playback.md` §7) and the My-rooms viewer count on
  the server side.

**Errors.** `invalid_payload` (bad currentTime / error length / unknown
participant), `room_not_found`, `internal`, `rate_limited` (sending faster
than the 30-message burst / 2 per second refill) → generic room-error toast.

```mermaid
sequenceDiagram
    autonumber
    participant PL as player
    participant PR as usePresenceReporter
    participant RS as RoomSocket
    participant RT as ws inbound
    participant ST as room state
    participant F as fanout
    participant O as other clients
    PL-->>PR: presence-change / 500 ms poll
    PR->>RS: participant:update paused loading error currentTimeMs
    RS->>RT: participant:update
    RT->>ST: apply_participant_update (CAS)
    RT->>F: presence:batch (immediate)
    F-->>O: presence:batch
    Note over F,O: ticker also emits presence:batch every 250 ms
```

---

## 2. Point at the video (shared pointer)

**Where it starts.** Holding the configured activation over the video picture
inside the room player: `web/app/components/player/RoomPointerLayer.vue` →
`web/app/composables/useCursorPointer.ts`.

**Preconditions.**

- Device settings (`web/app/stores/device-prefs.ts`, localStorage only):
  `pointerSharing` (default on), `pointerActivation` (`right` default,
  `middle`, or `key`), `pointerKey` (default `KeyP`). The Settings dialog
  exposes them.
- The player must be the native HTML video path: `native` is false for the
  YouTube IFrame, so no pointer is sent or drawn there.
- Any joined viewer, guests included. The UI gate is only "connected and
  snapshot seen" (`useRoomPlayback.sendCursorPoint`).

**Frontend chain.**

1. `pointerdown` with the configured mouse button (`preventDefault` so the
   middle button does not autoscroll and the right button does not open the
   context menu), or keydown of the configured key when the activation is
   `key` and the event is not from a typing field.
2. `track(clientX, clientY)` maps the point into the **picture rect**
   (`player/cursor-point.ts:pictureRect`, video intrinsic size inside the
   letterboxed box) and clamps to 0..1; outside the picture clears the marker.
3. Positions are sent at most every 50 ms while moving; a resting held pointer
   re-sends every 1000 ms. Release (pointerup of that button, window blur,
   keyup, leaving the picture, tab hidden, or turning sharing off) sends
   `{active:false}`.
4. `RoomPointerLayer` emits `cursor-point` upward; `Room.vue` →
   `sendCursorPoint(active, x?, y?)` sends `{type:'cursor:point', roomId,
   active, x?, y?}`.

**Wire.** `cursor:point {active, x?, y?}`. `x`/`y` are required when active,
finite, 0..=1.

**Backend chain.**

1. Router: `OpClass` has no entry for `cursor:point`, so it is not
   role-gated; the `CursorPoint` bucket is a 60-message burst with one cell
   per 50 ms (20/s).
2. `crates/ws/src/inbound/cursor_point.rs:handle_cursor_point` →
   `room_state_update` → `crates/schema/src/room/rules/presence/cursor.rs:
   apply_cursor_point`: sender must be a participant; sets or removes
   `playback.pointers[sender] {x, y, updatedAt}`; prunes every pointer older
   than 3 s; does **not** move the anchor or bump the revision. Persists, then
   fans out `room:control` (playback shape, which carries `pointers`).

**Store writes.** `room:{id}:state` `playback.pointers`.

**Resulting UI.**

- Others: `useRoomFeed.onControl` → `stores/room-pointers.ts:set(pointers)`;
  the view list excludes the viewer's own id, fades over the last 500 ms of
  the 3 s TTL on the **server clock**, and draws a dot + display name over the
  picture (`RoomPointerLayer`). The list re-evaluates on a 250 ms tick while
  any pointer is alive and stops when all have faded.
- Actor: the local dot (no name) follows the pointer and the native cursor is
  hidden while the point is inside the picture (`cursor-hidden` class).
- The room position never changes; nothing appears in the action log.

**Errors.** A non-participant sender or out-of-range coordinates →
`room:error` / `invalid_payload`; `rate_limited` when sending faster than the
bucket; `room_not_found` after deletion.

---

## 3. Choose a stream / quality (per viewer, per item)

**Where it starts.** The player's Settings → Quality submenu
(`SkinSettingsMenu.vue` / `SkinRadioList.vue`). On the native/HLS path the
pick changes the engine rendition, and `VideoJsPlayer.syncQuality` notices the
selected height no longer matches the prop and emits `stream-change(id)`;
`Room.vue` `@stream-change="chooseStream"` →
`useViewerMediaPreferences.chooseStream`. On the YouTube IFrame path the
quality list is the adapter's own (`YoutubeVideoRenditionList`) and a pick
changes only that viewer's YouTube quality; the iframe player emits no
`stream-change`, so nothing is persisted.

**Preconditions.** `canSend` = `canMutate` in `Room.vue` (the server gates
`viewer:media:preferences` as `Mutate`). The item must have
`mediaStreams` (from the resolver) for a non-null choice.

**Frontend chain.**

1. `chooseStream(id)` validates that `id` exists in the current item's
   `streams`, stores `streamId`, and sends
   `{type:'viewer:media:preferences', roomId, itemId, streamId}`.
2. `preferredSrc` becomes the chosen stream's own `src` when it has one, so
   `Room.vue` feeds the player a different source; otherwise the choice only
   alters the HLS rendition pin. The stream list is the chosen audio's own
   ladder when a Jellyfin rendition is chosen (`streamsForAudio`), so the
   pinned quality is that audio's master.
3. Device prefs are not involved for streams.

**Wire.** `viewer:media:preferences {itemId, streamId?, textTrackId?,
audioTrackId?}`; `null` clears that key; at least one key is required.

**Backend chain.** Router gate (`Mutate`) → no bucket →
`crates/ws/src/inbound/presence_media.rs:handle_viewer_preferences` →
`apply_viewer_preferences`: `itemId` must be in the playlist; ids bounded
(1–128); stores on the sender's `presence.preferences[itemId]` with a
strictly increasing `updatedAt`; keeps at most 50 items (oldest evicted);
persists. **No fan-out and no direct answer** — the choice is private; the
next `room:snapshot` carries it.

**Resulting UI.** Only the actor's player switches. Other viewers keep their
own choice or the default. A reconnect or reload is reconciled from the
snapshot (`parseOwnPreferences` → `stored` map → `resolveCurrent`).

**Errors.** Unknown item, no keys, over-long ids, unknown stream id in the
playlist sense (the server only checks the item, not the stream) →
`invalid_payload`; guest → `unauthorized`; `room_not_found`.

---

## 4. Turn captions on/off or pick a track

**Where it starts.** Three entry points, all funnelling into
`requestCaptionPick` (`web/app/player/caption-choices.ts`):

| Element | File | Pick |
| --- | --- | --- |
| Captions button (`aria-label` `Enable captions` / `Disable captions`) | `SkinCaptionsButton.vue` | `on` / `off` |
| Keyboard `c` | `web/app/components/player/skin/useSkinShortcuts.ts` | `on` / `off` (based on current showing state) |
| Captions submenu row (`Off` or a track) | `SkinTrackMenu.vue` | `off` or `{kind:'track', label}` |

**Preconditions.** At least one same-origin caption track is in the item's
`textTracks` (the player skips cross-origin tracks). Preference writes
require `canMutate`.

**Frontend chain.** `useViewerMediaPreferences.chooseCaption`:

- `track` → selection `{kind:'track', id}`, device prefs `subtitlesEnabled=on`
  and the track's language;
- `off` → `CAPTIONS_OFF_SELECTION`, device `off`;
- `on` → resolve the device/default track from the device language, device
  `on`;
- sends `textTrackId` for `track` (id) and `off` (`null`), **not** for `on`
  (no per-item change);
- applies the selected mode to the media element's `textTracks` directly (the
  `<track>` elements are rendered by the player) so captions do not remount
  the player.

The device prefs (`bakawatch.subtitlesEnabled`, `bakawatch.subtitleLanguage`)
are local; the per-item choice is the server preference.

**Backend chain.** Same as action 3; the server stores
`textTrackId:null` as "no stored track" and cannot distinguish "off" from
"no choice", which is why the client keeps `off` locally.

**Resulting UI.** Only the actor's captions change. On reload the per-item
track wins if it still exists; otherwise the device state decides.

---

## 5. Choose an audio track (Jellyfin per-track master, switchable audio)

**Where it starts.** Player Settings → Audio submenu
(`SkinTrackMenu.vue`), which lists either the store's native audio tracks or
the switchable renditions published by `useViewerMediaPreferences`
(`web/app/player/audio-choices.ts`). A switchable pick calls
`chooseSwitchableAudio` → `useViewerMediaPreferences.chooseAudio`.

**Frontend chain.** `chooseAudio(id)` finds the choice; only choices with
their own `src` are accepted; stores `audioId`, sends
`{type:'viewer:media:preferences', roomId, itemId, audioTrackId:id}`, then
publishes the new selection to the skin. The quality list follows the chosen
rendition: its `streams` (the ladder of that track's own masters) replace the
item's list, so a pinned quality keeps the audio. `Room.vue`'s `playerSrc` takes
the pinned stream of the chosen audio first, then `preferredAudioSrc` (the
per-track master URL), then the item source; each carries the chosen audio.
The player syncs back to the room position after the source swap.

**Backend chain.** Same message and store as actions 3/4
(`audioTrackId` key). No fan-out.

**Resulting UI.** The actor hears the chosen language; others are unaffected.
The skin marks the current audio selection and hides auto-dubbed labels under
`Auto-generated`.

**Note.** Native audio-track picks that the store handles itself (no `src`)
do not call `chooseAudio`; `readEntries` uses `selectAudioTrack` for them and
selecting one changes only the local element, with no server preference.

---

## 6. How presence and preferences render together

`presence:batch` entries include the participant's full `PresenceFields`,
including `preferences` (the per-item map). The snapshot's `participants` map
carries the same fields. `useViewerMediaPreferences.onSnapshot` reads the
viewer's own entry (`parseOwnPreferences(frame, selfUid)`) every time a
snapshot arrives, so a preference set on another device or before a reload is
re-applied when the item is the current one.

```mermaid
sequenceDiagram
    autonumber
    actor V as Viewer
    participant SK as Settings menu
    participant P as player
    participant VP as useViewerMediaPreferences
    participant RS as RoomSocket
    participant RT as ws inbound
    participant ST as room state
    participant F as fanout
    V->>SK: pick quality, captions, or audio
    SK->>P: local engine change (optional)
    P-->>VP: stream-change / caption pick
    VP->>RS: viewer:media:preferences itemId + key
    RS->>RT: viewer:media:preferences
    RT->>ST: apply_viewer_preferences (private)
    Note over RT: no direct answer, no fan-out
    RT->>F: next room:snapshot carries it
    F-->>RS: room:snapshot
    RS-->>VP: stored preference applied
```

---

## 7. Viewers strip moderation entry points

`RoomPresence.vue` builds the per-viewer menu from `presenceActions(user,
viewerRole)` (`web/app/components/room/presence-view.ts`): the owner may
set the role to `Owner`, `Co-host` or `Guest`, and `Kick`. Co-hosts and guests
get no menu. Those items call `useParticipantModeration.setRole` / `kick` (HTTP,
see `05-settings-and-moderation.md`).
