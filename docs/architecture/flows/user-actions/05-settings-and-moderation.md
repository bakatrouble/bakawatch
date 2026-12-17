# User actions: room settings and moderation

Scope: the room settings dialog (display name, slug rename, join password,
default join role, YouTube player, SponsorBlock), participant role changes,
kicks, and the delete-room entry point.

Where the UI lives: `web/app/components/room/RoomSettingsDialog.vue` (modal)
→ `RoomSettings.vue` (tabs General / Security / Playback) →
`RoomSponsorBlockSettings.vue`; opened from
`RoomSidebarActions.vue`'s gear (`aria-label="Room settings"`).
The dialog is only mounted when `canSettings` is true:
`room !== null && (canMutate || session.role === 'admin')`.
The Danger zone (Delete room) renders only when `canDelete`:
`room !== null && (isOwner || session.role === 'admin')`.

Every setting is one `PATCH /api/rooms/{id}/settings` call through
`web/app/composables/useRoomSecurity.ts:sendPatch` →
`web/app/api/http/rooms.ts:patchRoomSettings`; a request is in flight at most
once (`settingsPending`), and the anonymous identity pair is attached only
when there is no session.

**Common backend shape.** `crates/api/src/routes/rooms/settings.rs:
patch_room_settings` decodes `RoomSettingsPatch` (empty body = `{}`),
resolves the actor, and calls `crates/realtime/src/room/settings/mod.rs:
patch_settings`:

1. load the live room (`404`);
2. actor = session account, else the anonymous pair; neither → `403
   forbidden`;
3. an anonymous pair is verified against `room:{id}:identity` before any role
   is trusted (`403 unauthorized` on mismatch);
4. `authorize_and_validate` (see the matrix below) validates **every** field
   before any write, so a refusal changes nothing;
5. apply the validated patch to a copy: password hashing runs off-thread;
6. slug change → the rename path; otherwise fenced CAS write + fan-out
   (`hub::changes::publish_room_changed`: `room:snapshot` then
   `room:admission:changed`);
7. the handler answers `200` with the snapshot payload.

**Common frontend result.** `useRoomSecurity.sendPatch` merges the PATCH
answer locally (`mergePatchResponse`) and the socket's
`room:admission:changed` clears `settingsPending` and any inline error. The
snapshot also updates `web/app/stores/room.ts` (rooms/playlist/display name/etc.), so every
member sees the change. `settingsError` renders under the form.

**Permission matrix** (`crates/realtime/src/room/settings/validate.rs:
authorize_and_validate`):

| Field | Who |
| --- | --- |
| `joinPassword` | owner |
| `defaultRole` | owner |
| `youtubeIframe` | owner, or site admin |
| `displayName` | owner |
| `sponsorBlock` | owner |
| `slug` | owner **and** signed-in account |

A non-owner's role is the stored participant role, defaulting to `guest` (not
the room's default join role, unlike the playlist REST gate).

**Status mapping** (`SettingsRefusal`): `invalid_payload` → 400,
`unauthorized` / `forbidden` → 403, `room_not_found` → 404, `slug_taken` →
409, `slug_invalid` → 400, `internal` → 500. The client maps these to
sentences (`That slug is already taken.`, `That slug is not valid...`,
`You are not allowed to change these settings.`, `Room not found.`, problem
detail).

---

## 1. Change the room display name

**Where it starts.** Settings → General → `Room display name` input
(`aria-label="room display name"`, max 64) → `Save name` → `onSaveName`.

**Preconditions.** Owner only. Blank clears back to the slug.

**Frontend chain.** `setDisplayName(name)` trims; no-op when unchanged; else
`sendPatch({displayName: trimmed === '' ? null : trimmed})`. The response
merge sets `displayName` (null when cleared).

**Wire.** `PATCH /api/rooms/{id}/settings` body `{displayName: string|null,
identity?}`.

**Backend chain.** `apply_patch_with` → `room::display_name::set_display_name`
(rejects over-long/control characters → `invalid_payload`; `None` clears);
persist; fan-out snapshot + admission notice.

**Resulting UI.** Header title (`roomTitle(slug, displayName)`), My rooms row,
and settings draft all follow the snapshot. The slug (URL, room id, telemetry
key) does not change. No action-log entry.

---

## 2. Rename the room slug

**Where it starts.** Settings → General → `Room slug` input
(`aria-label="room slug"`, max 128) → `Save slug`. The field renders only for
`isOwner && signedIn`.

**Preconditions.** Owner, signed-in account, room owned by a user account
(anonymous-owned rooms are refused with `unauthorized`). The server normalizes
the slug (`normalize_custom_slug`) and requires the target to be free.

**Frontend chain.** `setSlug(next)` trims and no-ops when empty or unchanged;
`sendPatch({slug})`. On success, if `response.roomId !== roomId`, calls
`onRoomRenamed` (wired in `Room.vue`) → `connection.renameTo(nextId)`, the same
move the socket's `room:renamed` takes (see "Other members" below).

**Backend chain.** `patch_settings` detects `slug` and calls `rename`:

1. persist the mutated record (with the new `room_id`/`permanent:true`);
2. `store.rooms.rename_room(old, new, now)` moves the SQL row and the live
   keys; outcomes: `Renamed`, `Taken`, `NotFound`;
3. on `Renamed`: publish `room:renamed {roomId: old, payload:{roomId: old,
   nextRoomId: new}}` on the **old** channel (`s2c::room_renamed_event`), then
   the snapshot + admission notice on the new channel, then evict the old
   room cache;
4. on `Taken` / `NotFound` / store error: restore the original record and
   answer the matching status. A failed rollback is logged and the mutated
   record stays (`tracing::warn!`).

**Resulting UI.**

- Actor: URL and header move immediately (response + the rename move). The
  socket also receives `room:renamed` and gets the same move (harmless: the
  id is already joined).
- Every surface (room, player, embed, control) moves the same way
  (`web/packages/room/src/composables/useRoomRename.ts`): `beforeMove` sets the
  page's own id, then `socket.rejoin(next)` and `router.replace` to the same
  route name with the new id. The room page's `beforeMove` also keeps its
  store state: the instance is unchanged across a rename, so the store only
  re-files its room id (`renameRoom`), and the id watch in
  `useRoomConnection` skips the id it already joined (no second reset).
- Other members: the old slug stops delivering room events. Their next
  snapshot/capabilities confirm the new room.
- The room becomes permanent; My rooms lists it under `Permanent Rooms` after
  the rename.

**Errors.** `slug_taken` (409), `slug_invalid` (400), `unauthorized` (403),
`invalid_payload` (400 for blank).

```mermaid
sequenceDiagram
    autonumber
    actor O as Owner
    participant RS as RoomSettings
    participant SC as useRoomSecurity
    participant API as patch_room_settings
    participant RT as settings rename
    participant ST as Store
    participant F as fanout
    participant C as members
    O->>RS: new slug + Save slug
    RS->>SC: setSlug(next)
    SC->>API: PATCH settings {slug}
    API->>RT: patch_settings
    RT->>ST: CAS write + rename_room
    ST-->>RT: moved
    RT->>F: room:renamed (old channel)
    F-->>C: room:renamed
    C->>C: rejoin(next) + router.replace
    RT->>F: snapshot + admission (new channel)
    API-->>SC: 200 snapshot payload
    SC->>SC: onRoomRenamed -> renameTo (joinedId, store id, rejoin, router.replace)
```

---

## 3. Set or clear the join password

**Where it starts.** Settings → Security: `New join password` input
(`aria-label="new join password"`) → `Set password`; `Clear` clears an
existing password.

**Preconditions.** Owner.

**Frontend chain.** `setPassword(password)` (no-op when empty) →
`sendPatch({joinPassword: password})`; `clearPassword()` →
`sendPatch({joinPassword: null})`. On success the input clears (the component
does this when the promise resolves true).

**Backend chain.** `hash_join_change` hashes a new password off-thread
(argon2id hash + salt) before the write. `apply_patch_with`, inside the fenced
write: `None`/`Some(None)` → `clear_join_password` (disables the flag, clears
hash/salt, stamps `join_password_updated_at`, bumps `admission_version`);
`Some(Some((hash, salt)))` → `apply_join_password` (sets the stored hash and
salt, bumps version). An explicit empty string is refused earlier as
`invalid_payload`.
Persist, fan out snapshot + `room:admission:changed` (public view only; the
hash/salt never leave the server).

**Resulting UI.** The Security tab badge flips `Password on` / `No password`,
the admission version and "password updated" line update; `Clear` becomes
enabled/disabled accordingly. New joiners get `password_required`
(`01-room-entry.md` §6); existing members are unaffected.

---

## 4. Change the default join role

**Where it starts.** Settings → Security → `Default join role` select
(`guest` / `cohost`) → `onRoleSelect`.

**Preconditions.** Owner. `owner` is not offered and is refused if sent
(`invalid_payload`); explicit `null` is also refused (this field is not
tri-state).

**Frontend chain.** `setDefaultRole(role)` no-ops when unchanged; else
`sendPatch({defaultRole: role})`.

**Backend chain.** `set_default_role` (`crates/schema/src/room/rules/security.rs`) sets
`room_security.default_join_role` and bumps `admission_version`; persist +
snapshot + admission notice.

**Resulting UI.** Everyone's Security tab shows the new default and version.
New participants join with that role (`apply_join`), so their controls unlock
or lock on join. Existing participants keep their stored role.

---

## 5. Pin the YouTube player (IFrame vs proxy/HLS)

**Where it starts.** Settings → Playback → `YouTube player` select:
`IFrame player` (true), `Proxy / HLS` (false), `Server default` (null).

**Preconditions.** Owner, or site admin in any room. The field is rendered
for everyone who can open settings; the server refuses non-owners/non-admins.

**Frontend chain.** `setYoutubeIframe(value)` no-ops when unchanged; else
`sendPatch({youtubeIframe: value})`.

**Backend chain.** `set_youtube_iframe` stores `Some(true|false)` or `None`;
persist + snapshot + admission. The snapshot carries both the effective value
(`youtubeIframe`, override over `YOUTUBE_IFRAME_DEFAULT`) and the raw
override (`youtubeIframeOverride`).

**Resulting UI.** `web/app/stores/room.ts` updates `youtubeIframe`; the player picks
the IFrame path only when the effective value is true and the current source
is a YouTube URL (`RoomPlayer.youtubeVideoId`), so the stage may remount.
The settings select reflects `youtubeIframeOverride`.

---

## 6. SponsorBlock settings

**Where it starts.** Settings → Playback → SponsorBlock (owner only):
the on/off switch (`aria-labelledby="sponsorblock-enabled-label"`) and one
select per category (`Skip` / `Show only` / `Off`).

**Frontend chain.** `setSponsorBlock({enabled})` or
`setSponsorBlock({categories: {[category]: mode}})` → `sendPatch({sponsorBlock:
patch})`. Each change is its own PATCH; the section never guesses stored state
and renders from the snapshot.

**Backend chain.** `room/settings/sponsor.rs:set_sponsor_block`: unknown
category → `invalid_payload`; otherwise merge into
`state.sponsor_block` (defaults when absent), `updated_at = now`. Persist +
snapshot + admission. Note: this path does not bump `revision`;
clients learn the new settings from the snapshot, and the ticker's control
frame only follows if something else moved the revision.

**Resulting UI.** Seekbar marks (`sponsorMarks`) and the skip behaviour change
for everyone on the next snapshot; the in-progress/skipped toasts follow the
new modes (see `02-playback.md` §8).

---

## 7. Change a participant's role

**Where it starts.** Viewers strip (`RoomPresence.vue`), the owner's
per-viewer menu (`aria-label="Actions for <name>"`) → `Owner`, `Co-host` or
`Guest` checkbox (one checked). Rendered only when `presenceActions` allows it:
owner on any viewer other than themselves.

**Frontend chain.** `useParticipantModeration.setRole(userId, role)` →
`web/app/api/http/rooms.ts:updateParticipantRole` →
`PUT /api/rooms/{id}/participants/{userId}/role` body `{role, identity?}`.
Failures toast `Role not changed` + message; success needs no local step.

**Wire.** `PUT .../role` body `ParticipantRoleRequest {role: "cohost" |
"guest", identity?}` → `200` snapshot payload.

**Backend chain.** `crates/api/src/routes/rooms/role.rs:
update_participant_role` → `crates/realtime/src/room/participant_role.rs:
set_role`: resolve actor (session or verified pair), owner-only
(`unauthorized`), blank target `invalid_payload`, target must be a participant
(`target_not_in_room`), demoting the last owner is refused (`last_owner`);
`owner` is a valid role, so a promotion sets the owner role. Sets the role, logs
`participant.role {actor, target, role}`, persists, then:
- `publish_room_changed` → snapshot + `room:admission:changed` to the room;
- a **targeted** `session:capabilities` for the target user.

**Resulting UI.**

- Everyone: the viewers strip and snapshot show the new role badge; Logs shows
  the action.
- The target: the targeted `session:capabilities` is applied by the transport
  before forwarding (`transport/notices.rs:apply_targeted_notice` sets
  `sock.role`), so the server gate changes immediately; the client's
  `useRoomConnection.onCapabilities` updates `role`, `canMutate`,
  `canSettings`. No rejoin is needed.
- Unknown target: the menu item only exists for listed viewers, but a race
  can answer `404 target_not_in_room`, toasted.

**Errors.** `400 invalid_payload` / `last_owner`, `403 forbidden` /
`unauthorized`, `404 room_not_found` / `target_not_in_room`, `500`.

---

## 8. Kick a participant

**Where it starts.** Same per-viewer menu → `Kick` (owner: any non-owner;
co-host: guests only).

**Frontend chain.** `useParticipantModeration.kick(userId)` →
`web/app/api/http/rooms.ts:kickParticipant` →
`POST /api/rooms/{id}/participants/{userId}/kick` body `{identity?}`
(empty body is valid for a logged-in caller). Failure toasts
`Viewer not removed`; `cannot_kick_self` has its own text.

**Backend chain.** `crates/api/src/routes/rooms/kick.rs:kick_participant` →
`crates/realtime/src/room/participant_kick.rs:apply_kick`:
resolve actor; owner or co-host (`unauthorized`); target non-blank and not
self (`cannot_kick_self`); target a participant (`target_not_in_room`);
owner only (anyone but self); remove the participant
(drops their pointer), log `participant.kick`, persist, then publish in this
order:
1. targeted `room:kicked` to the target's sockets;
2. snapshot + admission notice to the room;
3. a fresh `presence:batch`.

**Resulting UI.**

- Target: toast `You were removed from this room`, then `/`. The transport
  drops the room from that socket before forwarding the notice, so the
  following room-wide frames skip it (`01-room-entry.md` §10).
- Others: the row disappears from the strip and the snapshot; Logs shows the
  kick.
- The target may rejoin immediately.

**Errors.** `400 cannot_kick_self`, `403 forbidden` / `unauthorized`,
`404 room_not_found` / `target_not_in_room`, `500`.

```mermaid
sequenceDiagram
    autonumber
    actor O as Owner
    participant RP as RoomPresence
    participant M as useParticipantModeration
    participant API as kick_participant
    participant RT as apply_kick
    participant F as fanout
    participant T as target socket
    participant C as other members
    O->>RP: menu on a guest -> Kick
    RP->>M: kick(userId)
    M->>API: POST participants/{id}/kick
    API->>RT: apply_kick
    RT->>F: targeted room:kicked
    F-->>T: room:kicked (room dropped from socket)
    RT->>F: snapshot + admission
    F-->>C: snapshot + admission
    RT->>F: presence:batch
    T->>T: toast + router.push(/)
```

---

## 9. Delete the room (entry point only)

The Danger zone button in `RoomSettingsDialog.vue` closes the settings dialog
and opens `DeleteRoomDialog`; the full path, backend cleanup, and the
`room:deleted` fan-out are documented in `01-room-entry.md` §11. The same
dialog component is reused by the admin room list
(`07-admin-and-listing.md`).

---

## 10. What the settings dialog cannot do

- Deletion is REST only (`DELETE /api/rooms/{id}`).
- There is no UI for the removed WS settings messages (`room:password:set`,
  `room:default-role:set`, `room:youtube-iframe:set`, `room:display-name:set`,
  `room:slug:set`); those types no longer exist in the router and would nack
  `invalid_payload`.
- Owner promotion after a departure has no dedicated UI: the prune path writes
  a `participant.role` entry with no actor, and Logs shows it as a role change.
