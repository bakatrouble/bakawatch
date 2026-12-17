# User actions: room entry and session lifecycle

Scope: opening the app, opening a room page, creating a room, joining an
existing room (with and without a password), join rejections, reconnects,
slug moves, leaving, being kicked, and the room being deleted.

UI selectors: the web app sets no `data-testid` attributes (verified: zero
occurrences under `web/app`). This document names elements by their visible
text, `aria-label`, `title`, or component instead.

Roles used below: `owner`, `cohost`, `guest`. The server derives the role
from the room record, never from the surface: `can_mutate` is true for owner
and co-host only (`crates/schema/src/room/rules/gate.rs:can_mutate`). Surface
(`room`, `player`, `control`, `embed`) is carried on the socket but does not
change the gate.

---

## 1. App load and session resolution

**Where it starts.** Any route. `web/app/App.vue` mounts `AccountControls`
(`web/app/components/account/AccountControls.vue`), which calls
`useSession().ensureKnown()` on mount.

**Frontend chain.**

1. `web/app/stores/session.ts:ensureKnown` → `fetchMe` (once per page load).
2. `fetchMe` → `api.me.getMe()` (`web/app/api/http/account.ts:getMe`) →
   `GET /api/me`.
3. The answer becomes the Pinia session (`status` is `logged-in` when
   `userId !== null`, else `anonymous`) and is seeded into the Pinia Colada
   query cache under `queryKeys.me`.

**Backend chain.** `crates/api/src/routes/account/me.rs:me` resolves the session
account through `crates/auth/src/caller.rs:session_account`, then answers
`{user, loginMethods, canCreateRooms, canChooseSlug}`.

**UI result.** Header shows a skeleton until `known` is true, then either the
account dropdown or `Log in` / `Register` / `Preferences` buttons.
`canCreateRooms` and `canChooseSlug` gate the landing-page actions.

**Route guards.** `web/app/router/index.ts:router.beforeEach` loads the
session for `meta.requiresAuth` routes (`/account`, `/admin`), sending an anonymous
visitor to `/` with the login modal open (the requested page is remembered and
the login returns there), and a logged-in non-admin to `/` for `/admin`. `/account` has a `beforeEnter` that opens the
account dialog and replaces the URL with the previous page.

---

## 2. Open a room page and join

**Where it starts.** Navigation to `/room/:id` (typed URL, a room link, a
`My rooms` row, the landing page form, or `/room/:id/embed`,
`/room/:id/player`, `/room/:id/control`).

**Preconditions.** None for viewing; creating may require a login or
`ALLOW_ANONYMOUS` depending on the target (see actions 3–6).

**Frontend chain.**

1. `web/app/pages/Room.vue` setup creates `new RoomSocket()` and
   `useRoomConnection({socket, route, router, session, fetchMe})`.
2. Most feature composables (`usePlaylist`, `useLocalShare`,
   `useRoomSecurity`, `useViewerMediaPreferences`) register their own S2C
   subscriptions on that socket; `useRoomFeed` is a thin facade whose handlers
   the page binds.
3. `useRoomConnection.bind` registers `room:snapshot`, `room:control`,
   `presence:batch`, `session:capabilities`, `session:clock`, `room:deleted`,
   `room:renamed`, `room:kicked`, `room:join:rejected`, then `onMounted`:
   - `fetchMe()`;
   - `room.value = {id, slug: id, ...}` (`id` is the route's room id; the room
     already exists, created over REST before this page opened);
   - anonymous session: `ensureAnonymousIdentity()` (in-memory pair for this
     page load) → `socket.connect({roomId, userId,
     userSecret, sessionKind:'room'})`;
   - logged-in session: `socket.connect({roomId, username:
     displayName || username || 'Member', sessionKind:'room'})`.
4. `web/app/realtime/ws.ts:RoomSocket.connect` → `open` →
   `BakawatchWebSocketAPIClient.connect()` opens `GET /api/ws`; on open the
   socket sends `room:join` (`sendJoin`): `{type, requestId, sessionKind,
   roomId, userId?, userSecret?, username?, joinPassword?}`. `roomId` is always sent.

**Wire.** `room:join` (client → server). No rate-limit bucket; never
role-gated (`crates/realtime/src/dispatch/router/mod.rs:route` skips the gate
for `room:join`).

**Backend chain.**

1. `crates/ws/src/transport/socket.rs:handle_socket` → `frame.rs:text_frame`
   parses the JSON into `ClientMessage::RoomJoin`
   (`crates/schema/src/ws/client.rs`), de-duplicates `requestId`
   (`transport/queue.rs:RequestIdDedupe`), and calls
   `crates/ws/src/inbound/mod.rs:dispatch_inbound_envelope`.
2. `Router::route` returns `RouteOutcome::Join`; `handle_join`
   (`crates/ws/src/inbound/join.rs`) runs:
   - `prepare_join`: `WsState::account_session` resolves the session to a
     `Caller` (`crates/auth/src/caller.rs`); an account display name fills
     `username` when the client sent none;
   - `join_display_fields_valid`: `username` longer than 64 chars nacks
     `room:error` / `invalid_payload`;
   - `state.backend().handle_join(payload, account, serve_config, now)` →
     `crates/realtime/src/dispatch/store_join.rs:handle_join_live`.
3. `handle_join_live`: `parse_join_payload` → `resolve_caller` (account wins,
   else anonymous `userId`+`userSecret`, else `identity_mismatch`) → a blank
   `roomId` is `room_not_found`; a named room that is live goes to `join_room`;
   a named room that is not live is `room_not_found`. Nothing is created here
   (creation is `POST /api/rooms`, action 3).
4. `join_room` verifies (or first stores) the anonymous identity hash through
   `store.live.identity_hash` / `identity::store_identity`, then runs
   `room_state_update` with `join_core::apply_join`
   (`crates/realtime/src/dispatch/join_core.rs`):
   `check_password` runs first, off-thread, against the record loaded just
   before the CAS; the commit then applies the verdict only if the stored hash
   is unchanged → role = `owner` when the caller holds the owner role (a stored owner row, offline or not), else
   `room_security.default_join_role` → `add_participant` (inserts the
   participant, clears `empty_since`).
5. `join_core::join_events` builds `[room:snapshot, session:capabilities,
   room:control]`.
6. `split_join_events` sends `room:snapshot` and `session:capabilities`
   directly on the joining socket (with a `viewerToken` attached by
   `hub::local_media::attach_viewer_token`; the implementation mints one for
   every joined user, and local-file playback consumes it), then
   `record_join_identity` stores `session_kind`, `role`, `user_id`, `caller`
   on the socket, and `announce_join`:
   - `sock.rooms.insert(room)`;
   - `registry.join(room, socket_id, user_id)`;
   - `hub::ticker::ensure_started(room, hub)`;
   - fan-out `room:control` to the room (the joining socket included).

**Store writes.** `room:{id}:state` (the fenced CAS write through the CAS loop);
for a first anonymous join also `room:{id}:identity` (hash only).

**Message flow.**

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as Room.vue
    participant SC as useRoomConnection
    participant RS as RoomSocket
    participant WS as ws transport
    participant RT as realtime join
    participant ST as Store
    participant F as fanout
    U->>UI: open /room/{id}
    UI->>SC: setup + bind()
    SC->>SC: fetchMe()
    SC->>RS: connect(room:join input)
    RS->>WS: GET /api/ws + room:join
    WS->>RT: handle_join
    RT->>ST: identity check + apply_join (CAS)
    ST-->>RT: new RoomState + role
    RT-->>WS: room:snapshot + session:capabilities
    WS-->>RS: direct frames on this socket
    RT->>F: room:control (structure)
    F-->>RS: room:control
    RS-->>SC: dispatch
    SC-->>UI: role, snapshotSeen, room id
```

**Resulting UI, actor.** `useRoomConnection.handleSnapshot` sets
`snapshotSeen`, calls `useJoinPassword.onSnapshotSeen` (clears the prompt),
then `useRoomFeed.onSnapshot` → `web/app/stores/room-snapshot.ts:onSnapshot`, which stores the
playlist (`state.playlist`), the action log (newest first), participants,
`youtubeIframe`, `displayName`, SponsorBlock settings, and resets the control
clock. `session:capabilities` sets `role`, `canMutate`, `canSettings`,
`canDelete`; `isOwner` is `role === 'owner'`. The page adopts the snapshot's
`roomId` only when it differs from the URL (a slug rename), via
`router.replace({name:'room', params:{id}})`.

**Resulting UI, other members.** The `room:control` structure frame updates
their store (playlist and position) through `onControl`; `presence:batch` from
the 250 ms ticker adds the new viewer within a tick.

---

## 3. Create a room with a random slug

Creation is REST (`POST /api/rooms`). The join is a separate socket step that
happens on the room page after the room exists.

**Where it starts.** `web/app/pages/Landing.vue`: the dice button
(`aria-label="random room"`) → `onRandomRoom`.

**Preconditions.** `session.canCreateRooms` (from `GET /api/me`, which
reflects `ALLOW_ANONYMOUS` for anonymous callers). When false the page shows
`Room creation is disabled for guests right now. Log in first.` and sends
nothing.

**Frontend chain.** `createAndOpen(null)` → `api.rooms.createRoom(null,
anonymousPair())` (`web/app/api/http/rooms.ts`, generated `createRoomHandler`).
Anonymous callers send the browser-kept pair (`ensureAnonymousIdentity`);
logged-in callers send none. On `201` the page navigates to
`router.push({name:'room', params:{id: roomId}})`; the room page then joins
that id like action 5.

**Backend chain.** `POST /api/rooms` (`crates/api/src/routes/rooms/create.rs`):
the session caller, else `anonymous_caller(identity)`. `create_room`
(`crates/realtime/src/room/lifecycle/admission/create.rs`): `decide` →
`SlugMode::Random`; `slugs::claim_random_slug` generates and retries a slug,
writing `create_room_state` (creator = caller, as an offline owner; `OwnerKind::Anonymous` or `User`,
`permanent: false`). The claim writes the SQL registry row; then `finish_claim`
stores the anonymous owner's identity as a hash. A failure in `finish_claim`
releases the claim, so the request can be retried.

**Store writes.** `room:{id}:state`, `room:index` (slug claim),
`room:{id}:identity`
for anonymous owners, SQL `rooms` row.

**Resulting UI.** The URL becomes `/room/<generated-slug>`; the room page joins
and renders the empty stage with `No items yet.` Other members do not exist
yet.

**Errors.** `create_forbidden` (403) → `Room creation is disabled for guests
right now. Log in first.`; `401` → `Log in to create a room.`; other failures
show the problem text inline on the landing page. The room is not created
in those cases.

---

## 4. Create a room with a custom slug (signed-in)

**Where it starts.** `web/app/pages/Landing.vue`, the `Custom slug (logged in)`
form (`aria-label="custom slug"`), shown only when
`session.canChooseSlug` → `onCustomSlug`.

**Preconditions.** Logged-in account. The form validates locally with
valibot: 1–128 chars, `^[a-z0-9\-_]+$`.

**Frontend chain.** `claimOrOpen(slug)` → `createRoom(slug, null)`. On `201`
the page navigates to `/room/<slug>`; the room page joins it (action 5). On
`slug-taken` the page navigates to `/room/<slug>` as well: the existing room
opens, as a typed name always did.

**Backend chain.** `create_room` → `decide` for `Caller::Account` with
`Some(raw)` → `slugs::normalize_custom_slug`; invalid → `slug_invalid` (400).
A live record already present → `slug_taken` (409). Otherwise
`slugs::claim_custom_slug` claims atomically with `permanent: true`; a lost
claim race is `slug_taken` (409). A registry row for the slug with no live
record is the same `slug_taken`, and the refused create leaves nothing behind.

**Store writes.** Same keys as action 3; the record is `permanent: true`.

**Resulting UI.** The room opens with the chosen slug; later the room appears
under `Permanent Rooms` in `My rooms` (`permanent` comes from the record).

**Errors.** `slug_invalid` → `That slug is not valid. Use 1–128 chars: a–z,
0–9, - or _.` (inline). `slug_taken` is not an error here: it opens the
existing room. Anonymous custom slugs are refused with
`custom_slug_requires_login` (action 7), which cannot happen from this form
because only logged-in callers see it.

**Typed name in the paste box.** A logged-in caller who types a plain name
(not a link) into the top box gets the same create-or-open (`claimOrOpen`).
Anonymous callers and links only open the room.

---

## 5. Join an existing room (no password)

**Where it starts.** Any navigation to `/room/:id` for an existing room.

**Frontend chain.** Same as action 2; `room:join` carries the slug.

**Backend chain.** `handle_join_live` → `store.live.get_state(slug)` returns
the record → `join_room` → identity check → `apply_join` (no password, role =
owner by id or `default_join_role`) → `join_events`. A slug that is not live is
refused with `room_not_found` (action 7); a join never creates a room.

**Wire.** `room:snapshot`, `session:capabilities` on the joining socket;
`room:control` fanned out to the room.

**Resulting UI.** Actor and existing members see the same state; the new
participant appears in the viewers strip after the next `presence:batch`.

**Note.** A socket that is already joined and sends `room:join` again (the
rename re-join, action 8; or `retryJoin`) simply repeats this flow. The
participant row is replaced (`add_participant` inserts), so `connected_at`
and presence reset.

---

## 6. Join a room that has a password

**Where it starts.** Same join; the first `room:join` carries no
`joinPassword` and is rejected.

**Frontend chain.**

1. Server answers `room:join:rejected {reason:"password_required"}`.
2. `web/app/composables/useJoinPassword.ts:onJoinRejected` sets
   `needsPassword = true`, `passwordInvalid = false` and clears the error
   toast. `RoomPlayerArea` renders `JoinPasswordPrompt`
   (`web/app/components/room/JoinPasswordPrompt.vue`) instead of the player.
3. The user types the password and submits → `onPasswordSubmit` →
   `RoomSocket.retryJoin(password)`, which stores the password **in memory
   only** (`this.joinInput`) and re-sends `room:join` with `joinPassword`.
4. Wrong password → `invalid_password` → `passwordInvalid = true`; the prompt
   shows the invalid state and the user can retry.
5. Accepted → `room:snapshot` → `onSnapshotSeen` clears both flags and the
   player mounts.

**Backend chain.** `store_join::join_room` → `dispatch::join::check_password`
(off-thread argon2id verify through `identity::argon::verify_join_password_async`
against `room_security.join_password_hash`), then `join_core::apply_join` inside
the CAS mutation: no password configured → pass; configured and no password
given → `password_required`; mismatch → `invalid_password`. The commit refuses
a verdict whose stored hash has changed (`invalid_password`), so a rejected
password leaves the record untouched.

**Wire.** `room:join` (with `joinPassword`) → `room:join:rejected` or the
normal join triple.

**Resulting UI.** Actor: player or empty stage after acceptance. Other
members: the new participant appears in the viewers strip on the next
presence batch, and the join's `room:control` re-syncs their structure view.
`room_join` telemetry records `password_required` / `invalid_password` /
`accepted`.

**Also on the surface pages.** `/room/:id/player` and `/room/:id/embed` run
their own inline copies of this gate (`web/app/pages/Player.vue`,
`web/app/pages/Embed.vue`): same `needsPassword` / `passwordInvalid` refs,
same `retryJoin`. The socket there uses `sessionKind: 'player'` or `'embed'`.
`/room/:id/control` has no password gate: a rejection is toasted as a room
error and the panel stays view-only.

**Diagram (both password and non-password joins).**

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant UI as JoinPasswordPrompt
    participant JP as useJoinPassword
    participant RS as RoomSocket
    participant WS as ws transport
    participant RT as join_core
    U->>RS: room:join (no password)
    RS->>WS: room:join
    WS->>RT: apply_join -> check_password
    RT-->>WS: room:join:rejected password_required
    WS-->>RS: room:join:rejected
    RS-->>JP: onJoinRejected
    JP-->>UI: needsPassword = true
    U->>UI: type password + submit
    UI->>JP: onPasswordSubmit
    JP->>RS: retryJoin(password)
    RS->>WS: room:join + joinPassword
    WS->>RT: apply_join -> check_password
    alt correct
        RT-->>WS: room:snapshot + capabilities
        WS-->>RS: room:snapshot + capabilities
        RS-->>JP: onSnapshotSeen
        JP-->>UI: prompt cleared
    else wrong
        RT-->>WS: room:join:rejected invalid_password
        WS-->>RS: room:join:rejected invalid_password
        RS-->>JP: onJoinRejected
        JP-->>UI: passwordInvalid = true
    end
```

---

## 7. Join rejections other than the password gate

All arrive as `room:join:rejected {reason, roomId}` and are handled by
`useJoinPassword.onJoinRejected` (Room page) or the inline copies on
Player/Embed.

| reason | when the server sends it | UI text |
| --- | --- | --- |
| `room_not_found` | the named room is not live, or no room id was sent; nothing is created | the not-found state: toast `This room does not exist.` and a return to `/` on the room page; `This room does not exist.` inline on player, embed and control. The server cannot tell a deleted room from one never created. No retry. |
| `invalid_payload` | the join payload does not decode | generic `Cannot join this room` / `Room error.` toast |

Room creation refusals (`create_forbidden`, `custom_slug_requires_login`,
`slug_taken`, `slug_invalid`) are not join reasons any more. They answer
`POST /api/rooms` as problems and render on the landing page (actions 3 and 4).
| `identity_mismatch` | no account and no `userId`+`userSecret`, or the stored hash rejects the secret | generic `Cannot join this room` / `Room error.` toast (the frame carries no message text) |
| `rate_limited` | more than 10 `room:join` attempts in 1 minute for this room and user (`RoomLimits`, `MessageKind::RoomJoin`); checked before the password verify | generic `Cannot join this room` / `Room error.` toast (`useRoomJoin.onJoinError`; the join path does not map `rate_limited` to the rate toast) |

**Reconnect suppression.** `RoomSocket.dispatch` sets `joinRejected = true`
on any `room:join:rejected` and `scheduleReconnect` refuses to run while it
is set, so a rejected join does not loop. A successful `room:snapshot` or
`session:capabilities` clears the latch. A `room_not_found` refusal therefore
never reconnects, and a reopened URL of a deleted room is refused the same way.

**Backend mapping.** `crates/realtime/src/dispatch/join.rs:JoinReject::reason`
gives the wire strings; `crates/realtime/src/dispatch/store_join.rs` builds
`rejected_event`. Creation refusals use `RejectReason`
(`crates/realtime/src/room/lifecycle/admission/mod.rs`) and map to problems in
`crates/api/src/routes/rooms/create.rs`.

**Embed-only reasons.** `web/app/pages/Embed.vue:onJoinRejected` also maps
`media_unsupported` / `media_url_unsupported` to
`MediaUnsupportedView`. The current server join flow never emits these
strings (`JoinReject` has no such variant), so this branch is unreachable
with this backend — recorded here as unclear/legacy.

---

## 8. Reconnect after a dropped socket, and re-join after a slug rename

**Reconnect.** `RoomSocket.open` installs `client.onClose`; when the socket is
still current and not deliberately closed, `scheduleReconnect` waits
`min(10 s, 500 ms · 2^attempt) · (0.8...1.2)` (jitter) and re-opens, re-sending
the stored `room:join` input (including a retried join password) on open.
`onStatusChange` drives `connected` and `useConnectionToast` (`Reconnecting...`,
`Connected`). Status transitions are logged by `web/app/telemetry/events.ts`.

**Server side.** A reconnect is a new socket: new `SocketId`, new registry
entry, `add_participant` replaces the participant row (presence resets),
`ensure_started` sees the room already has a ticker. The room state itself is
unchanged.

**Slug rename (`room:renamed`).** The owner's `PATCH /api/rooms/{id}/settings
{slug}` (see `05-settings-and-moderation.md`) publishes `room:renamed
{roomId, payload:{roomId, nextRoomId}}` on the **old** slug's channel, then
the snapshot on the new one. `useRoomConnection.onSocketRenamed` reads
`nextRoomId` and calls `useRoomRename`'s `moveTo(next)`, the same move the
REST answer takes: `beforeMove` sets `joinedId`, the room shell and the store's
room id, then `socket.rejoin(next)` (re-sends `room:join` for the new slug)
and `router.replace` to the new id. The player, embed and control pages run
the same composable with their own route name. The old slug is dead.

```mermaid
sequenceDiagram
    autonumber
    participant RS as RoomSocket
    participant WS as ws transport
    participant RT as settings rename
    participant F as fanout
    RS->>WS: socket drops / close
    WS->>WS: close_socket -> leave_all + presence:batch
    RS->>RS: scheduleReconnect (backoff)
    RS->>WS: reconnect + room:join
    WS-->>RS: room:snapshot + capabilities

    RT->>F: room:renamed (old slug)
    F-->>RS: room:renamed
    RS->>WS: room:join nextRoomId
    RS->>RS: moveTo: joinedId, store id, rejoin(next), router.replace(/room/next)
```

---

## 9. Leave a room (navigate away, close the tab, or unmount)

**Where it starts.** Route change away from the room page, or tab close. No
button sends a "leave" message.

**Frontend chain.** `useRoomConnection.bind`'s `onBeforeUnmount` disposes the
connection toasts and calls `socket.close()` (sets `closed`, clears the
reconnect timer, closes the WebSocket). Page-local feature subscriptions
(`usePlaylist`, `useLocalShare`, `useRoomSecurity`,
`useViewerMediaPreferences`) unregister in their own `onUnmounted`.

**Backend chain.** The transport sees the close:
`crates/ws/src/transport/close.rs:close_socket` →
`hub::local_media::provider_socket_closed` (a local-file provider stops being
counted as online) → `registry.leave_all(socket)` returns departures (rooms
where the user's last socket left) → `hub::departure.rs:note_participants_left`
removes each participant row (`remove_participant`, which also drops that
user's pointer and stamps `empty_since` when the room empties) and fans
out `presence:batch` immediately → `note_rooms_quiet` stamps
`empty_since` on rooms with no members left.

**Store writes.** `room:{id}:state` (participant removal, `empty_since`).

**Resulting UI, others.** The departed viewer disappears from the viewers
strip on the next `presence:batch` (immediate, not ticker-paced).

**Note.** The participant row is ephemeral; the durable role lives in the SQL
half and is restored on rejoin (the comment in
`crates/realtime/src/hub/departure.rs`). The store leaves the room record
itself in place; sweeping is a separate lifecycle (`crates/realtime/src/room/lifecycle/sweep.rs`).

---

## 10. Being kicked

**Where it starts.** Another user (owner, or a co-host on a guest) runs the
kick action (`05-settings-and-moderation.md`).

**Wire.** Server → target user's sockets only:
`room:kicked {roomId, payload:{roomId}}` (`FanoutEvent::room_target`).

**Frontend chain.** `useRoomConnection` subscribed `room:kicked` →
`handleRoomKicked`: `toasts.warning('You were removed from this room')` then
`router.push('/')`. The socket stays open until the page unmount closes it.

**Backend chain before delivery.** On the target's socket the transport calls
`crates/ws/src/transport/notices.rs:apply_targeted_notice` **before**
forwarding: it removes the room from `sock.rooms` and calls
`registry.leave(room, socket)`. Room-wide events published afterwards (the
snapshot and presence batch from `apply_kick`) therefore never reach this
socket.

**Store writes.** The kicker's request removed the participant row and
appended a `participant.kick` action-log entry
(`crates/realtime/src/room/participant_kick.rs`).

**Resulting UI, actor/others.** The room snapshot no longer lists the kicked
participant; the viewers strip updates. The kicked user sees the landing page
and may rejoin immediately (nothing is blocked server-side beyond the removed
row).

---

## 11. The room is deleted

**Where it starts.** Owner: settings → Danger zone → `Delete room` → type the
slug (`web/app/components/room/DeleteRoomDialog.vue`) → `useRoomDelete`
→ `DELETE /api/rooms/{id}`. Admin: `AdminRooms` delete button, same endpoint.
Deletion is REST only; there is no WS delete message.

**Full path (owner UI).**

1. `web/app/composables/useRoomDelete.ts:onConfirmDelete` → mutation →
   `web/app/api/http/rooms.ts:deleteRoom` → `DELETE /api/rooms/{id}` with
   `{confirm, identity?}` (the anonymous pair is attached when the browser has
   one; a session cookie wins server-side).
2. `crates/api/src/routes/rooms/mod.rs:delete_room_handler` →
   `crates/realtime/src/room/lifecycle/delete/request.rs:request_delete`:
   load room (`404`), resolve actor (session or pair; none → `403`), owner or
   site admin (`403`), confirm equals the slug (`400`), then
   `delete_room` (removes the state, identities, presence, local-media meta
   and index sets, previews, viewer capabilities, `room:index`,
   pending prunes, SQL registry row; an admin deleting
   someone else's room appends one SQL `audits` entry).
3. On success the handler publishes `room:deleted` to the room and removes the
   registry entry, then answers `204`.
4. `useRoomDelete` closes the dialog and `router.push('/')`.

**Other clients.** They receive `room:deleted`
(`crates/realtime/src/dispatch/s2c.rs:room_deleted_event`). The transport
sends that frame and then closes the socket with code 1000 / `room deleted`
(`frame.rs:fanout` → `is_room_deleted`). Clients:
`useRoomConnection.handleRoomDeleted` clears the delete dialog, warns
`Room deleted` / `This room was deleted.` and navigates to `/`. On Player /
Embed / Control the frame has no registered handler, so the socket simply
closes.

**Errors (actor).** `400 confirm_mismatch`, `403 forbidden`, `404
room_not_found`, `500 internal_error`; the dialog stays open with the mapped
text (`Confirmation does not match the room slug.`, etc.). All are also
reachable from `AdminRooms`, which shows its own `Log in as a site admin to
delete rooms.` for `401`.

```mermaid
sequenceDiagram
    autonumber
    actor O as Owner
    participant D as DeleteRoomDialog
    participant H as api/http/rooms
    participant A as api delete_room_handler
    participant RT as delete request_delete
    participant ST as Store
    participant F as fanout
    participant C as other clients
    O->>D: type slug + Delete room
    D->>H: deleteRoom(id, confirm)
    H->>A: DELETE /api/rooms/{id}
    A->>RT: request_delete
    RT->>ST: ownership + confirm + delete_room
    ST-->>RT: deleted
    RT->>F: room:deleted
    F-->>C: room:deleted then close 1000
    A-->>D: 204
    D->>D: close + router.push(/)
    C->>C: toast + router.push(/)
```

---

## 12. A room no longer exists during use

**Where it starts.** Any mutation or read targeting a deleted/expired slug.

**Wire.** `room:error {code:"room_not_found"}` on the socket, or HTTP `404`
with problem type `room_not_found` on REST calls.

**Frontend chain.** `web/app/composables/useRoomErrorToast.ts` toasts
`Room error` + `Room not found.` and calls the page's `onRoomMissing`, which
is `router.push('/')` (`Room.vue`). REST failures surface through their
composable's own message (`Room not found.`) without navigation.

**Note.** Passive sockets are normally disconnected by the `room:deleted`
path, so this is mostly reachable for a stale link or a deleted room whose
client missed the notice.

---

## 13. Surface pages: player, embed, control

- `web/app/pages/Player.vue` (`/room/:id/player`): joins with
  `sessionKind:'player'`; shows only `RoomPlayer` (or
  `JoinPasswordPrompt`) and a `Connecting to room...` / `Nothing queued yet.`
  line. It reads the anonymous identity from the URL hash
  (`useHashIdentity.readHashIdentity`, `#uid=&secret=`) before falling back to
  localStorage or the session; the hash is stripped with
  `history.replaceState`. It sends playback/seek but no presence, playlist or
  settings messages.
- `web/app/pages/Embed.vue` (`/room/:id/embed`): the same player and password
  gate with `sessionKind:'embed'`, and shows `?media=<url>` only in the
  unsupported-media view; nothing is sent on `room:join`. It does not read the URL hash; the anonymous pair comes from
  localStorage, or the session cookie. The page also has a `MediaUnsupportedView` branch for `media_unsupported` reasons the
  server never sends (see action 7).
- `web/app/pages/Control.vue` (`/room/:id/control`): `sessionKind:'control'`,
  renders `ControlPanel`; sends `playback:play`, `playback:pause`,
  `playback:seek` (±10 s from the projected clock) and `playback:rate`
  (0.5/1/1.25/1.5/2 clamped to 0.25–3). It reads the hash identity first too.
  No join-password prompt; a view-only badge appears when the role is guest.
