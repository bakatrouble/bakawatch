# Server → client: notices, session frames, errors

Sources: `crates/schema/src/shared/room/notices/*`,
`crates/schema/src/ws/server/message.rs`,
`crates/realtime/src/dispatch/{s2c,join,router/checks}.rs`,
`crates/ws/src/transport/{heartbeat,notices,frame}.rs`,
`crates/ws/src/inbound/join.rs`,
`crates/realtime/src/room/{lifecycle/delete,participant_kick,participant_role,settings}`,
`crates/api/src/routes/rooms/*`,
`crates/media/src/local/{relay,serve}.rs`,
`web/src/composables/{useRoomConnection,useJoinPassword,useRoomErrorToast,useRoomSecurity}.ts`.

Eight message types that announce a lifecycle, capability, clock or refusal
event rather than room state. Each is a `ServerMessage` variant; the fan-out
carries the typed message and the transport serialises it with
`ServerMessage::into_text()`.

| Type | Room scoped | Recipients | Built by |
| --- | --- | --- | --- |
| `room:deleted` | yes | room, then sockets close | `s2c::room_deleted_event` |
| `room:renamed` | yes (old slug) | old slug's room | `s2c::room_renamed_event` |
| `room:kicked` | yes | target user | `s2c::room_kicked_event` |
| `room:join:rejected` | payload `roomId` | sender | `dispatch::join::rejected_event` |
| `room:admission:changed` | yes | room | `s2c::admission_changed_event` |
| `session:capabilities` | yes | sender, or target user | `dispatch::join::capabilities_event`, `s2c::capabilities_event_full` |
| `session:clock` | no | sender | `transport::heartbeat::clock_message` |
| `room:error` | no | sender, or target user | `router::checks::error_event`, `error_event_with_reason` |

## `room:deleted`

### Wire shape

`{type: "room:deleted", roomId, payload: {roomId}}`.

### Emitters

| Emitter | Trigger | Scope |
| --- | --- | --- |
| `inbound::join::delete_and_announce` | WS `room:delete` succeeded | `FanoutEvent::room` |
| `room::lifecycle::delete::request::request_delete` | REST `DELETE /api/rooms/{id}` succeeded | `FanoutEvent::room` |

Both then remove the room from the registry. The record itself is already gone
before the event is published.

### Delivery and the close

`FrameContext::fanout` treats a delivered `room:deleted` as terminal: it queues
the frame, then ends the socket with close code 1000 "room deleted". Member
sockets therefore receive exactly one `room:deleted` and then a close.

```mermaid
sequenceDiagram
    participant O as "owner / REST caller"
    participant H as "delete handler"
    participant F as Fanout
    participant S as "member socket"
    O->>H: delete
    H->>H: delete every room key family
    H->>F: room:deleted (room)
    F->>S: room:deleted
    H-->>S: close 1000 "room deleted"
```

### Client reaction

`useRoomConnection.handleRoomDeleted`: clears the delete dialog, warns "Room
deleted", navigates to `/`. The socket is closed by the server; the page
unmount closes the client side.

## `room:renamed`

### Wire shape

`{type: "room:renamed", roomId, payload: {roomId, nextRoomId}}` — `roomId` is
the old slug (the channel the frame travels on), `nextRoomId` the slug to
re-join.

### Emitter

`room::settings::patch_settings` → `rename` (`crates/realtime/src/room/settings/mod.rs`),
after `store.rooms.rename_room` returned `RenameOutcome::Renamed`:

1. `room:renamed` published on the **old** slug (`FanoutEvent::room(old, …)`),
   so sockets still joined to the old slug hear it.
2. `publish_room_changed` on the **new** slug (snapshot + admission change).
3. `room_cache.evict(old)`.

A `RenameOutcome::Taken` / `NotFound` / store error rolls the record back and
returns an HTTP error; no socket event is sent.

`room:renamed` is `ServerMessage::RoomRenamed`, built by
`s2c::room_renamed_event` from `RoomRenamedMessage` (see
[11-asyncapi-check.md](11-asyncapi-check.md)).

### Client reaction

`useRoomConnection.onSocketRenamed` reads `nextRoomId` from `payload`, calls
`socket.rejoin(next)` (which replaces `joinInput.roomId` and re-sends
`room:join` immediately when open, so later reconnects use the new slug), and
`adoptRoomId(next)` (room ref + `router.replace`).

The web app itself triggers renames over `PATCH /api/rooms/{id}/settings`
(`useRoomSecurity.sendPatch` with `slug`); the socket frame is how every other
member learns about it.

## `room:kicked`

### Wire shape

`{type: "room:kicked", roomId, payload: {roomId}}`.

### Emitter

`room::participant_kick::apply_kick` (REST `POST
/api/rooms/{id}/participants/{userId}/kick`): after the participant row is
removed and the action log written, the target's sockets get
`FanoutEvent::room_target(room, target, room:kicked)`, then the room gets the
snapshot and a fresh `presence:batch`. The kicked frame goes first, because the
transport drops the room from the target's membership when it applies the
notice, and later room events would skip that socket.

### Delivery and client reaction

`transport::notices::apply_targeted_notice` removes the room from
`sock.rooms` and `registry.leave(room, socket)` **before** forwarding the
frame. `useRoomConnection.handleRoomKicked` warns "You were removed from this
room" and navigates to `/`. Rejoining is not blocked by the server.

## `room:join:rejected`

### Wire shape

`{type: "room:join:rejected", payload: {reason, roomId}}` — no top-level room;
`payload.roomId` is `null` when no room was resolved.

### Emitter

`dispatch::join::rejected_event`, called from the join flow only:
`store_join::handle_join_live` (unparsable payload, caller mismatch, password
gate, identity mismatch, `room_not_found`, rate limit). Sent as a
direct reply on the sender's socket; never fanned out.

### Reasons

`password_required`, `invalid_password`, `room_not_found`, `invalid_payload`,
`identity_mismatch`, `rate_limited`.
`JoinReject::RateLimited` serialises as `rate_limited` when the `(room, user)`
`room:join` bucket is spent (`store_join::handle_join_live`).

### Client reaction

`useJoinPassword.onJoinRejected` (room page) and the `Player.vue` /
`Control.vue` / `Embed.vue` copies: password reasons open the password prompt,
`room_not_found` shows the not-found state (`This room does not exist.`, the
room page leaves to `/`), anything else goes to the join-error toast. `RoomSocket.dispatch` sets `joinRejected` when the frame carries a
non-empty `reason`, which stops the reconnect loop until a snapshot,
capabilities frame, `retryJoin`, or `connect` clears it.

## `room:admission:changed`

### Wire shape

`{type: "room:admission:changed", roomId, payload: {roomId, security, revision}}`.

`security` is `RoomSecurityPublic`:
`joinPasswordEnabled` (bool), `joinPasswordUpdatedAt` (i64?, omitted when
absent), `admissionVersion` (u64), `defaultJoinRole` (`owner`/`moderator`/`guest`
— in practice `guest` or `moderator`). The password hash and salt never leave
the server.

### Emitters

`hub::changes::publish_room_changed` publishes the snapshot first, then this
frame. Callers:

| Caller | REST route |
| --- | --- |
| `room::settings::patch_settings` | `PATCH /api/rooms/{id}/settings` (password, default role, IFrame, display name, SponsorBlock, slug) |
| `room::participant_kick::apply_kick` | `POST /api/rooms/{id}/participants/{userId}/kick` |
| `room::participant_role::set_role` | `PUT /api/rooms/{id}/participants/{userId}/role` |

Recipients: every socket in the room.

### Client reaction

`useRoomSecurity` subscribes: `onAdmissionChanged` merges the security fields
into its `security` ref, clears the pending settings state and the inline error
(the PATCH landed). `extractRoomSecurity` accepts the nested `security` object,
a flat frame, or a snapshot's `roomSecurity`, so both frames feed the same
state.

## `session:capabilities`

### Wire shape

`{type: "session:capabilities", roomId, payload: {roomId, userId, role, canMutate, viewerToken?}}`.

`role` is `owner` / `moderator` / `guest`; `canMutate` is `role != guest`;
`viewerToken` appears only when a range-route capability was minted (join on a
local-file-capable store, or `viewer:remint`).

### Emitters

| Emitter | Recipients | Trigger |
| --- | --- | --- |
| `inbound::join::handle_join` → `attach_viewer_token` | sender | accepted join |
| `inbound::local_media::handle_viewer_remint` → `capabilities_event_full` | sender | `viewer:remint` |
| `room::participant_role::set_role` → `capabilities_event(room, target, role)` | target user's sockets | REST role change |

The role-change frame is published with `FanoutEvent::room_target`, and the
transport applies it: `apply_targeted_notice` sets `sock.role` so the
server-side gate for later commands uses the new role immediately.

### Client reaction

`useRoomConnection.onCapabilities`: parses the role (falls back to
`canMutate`), updates `room.isOwner`, and forwards the frame to
`room.onCapabilities`, which stores `viewerToken` + `userId` as the viewer
capability. `currentSrc` rebuilds `/api/media/local/...` sources with
`?vt=…&uid=…`; without a token a local source becomes `""` rather than a guess.

## `session:clock`

### Wire shape

`{type: "session:clock", payload: {serverNowMs, rttMs}}` — no room, no
`requestId`.

### Emitter

`transport::frame::Heartbeat::clock_after_pong` on every client pong:
`rttMs` = time since the last server ping (0 when no ping was sent), then
`clock_message(now_ms(), rtt_ms)` serialises `ServerMessage::session_clock`.
Server pings go out every `PING_INTERVAL` (20 s); a peer that stops ponging is
dropped after `PONG_TIMEOUT` (30 s) with close 1001.

### Client reaction

`useRoomFeed.onClock` calls `observeServerNowMs(message.serverNowMs)` — the
NTP-style offset blend in `web/src/player/server-clock.ts` (0.2 blend, 10 s
outlier rejection) — and then `store.applyToPlayer(...)`, so drift and a missed
play/pause are corrected about once per clock tick. The web client ignores
`rttMs` (it calls `observeServerNowMs` without it), so its offset uses half-RTT
0 while `getLastRttMs()` stays 0. The `Player`, `Control`, and `Embed` pages do
the same offset observation.

## `room:error`

### Wire shape

`{type: "room:error", payload: {code, reason?, retryAfterMs?}}` — no room, no
`requestId`. `retryAfterMs` rides only on `rate_limited`; `reason` carries
resolver/preview detail.

### Emitters

1. Direct replies: `send_values(out_tx, &[error_event(code, retry)])` from the
   transport (`nack_unparsable`, `dispatch_inbound_envelope`), the router
   (`rate_limited`, `unauthorized`, `invalid_payload`), and every handler's
   validation/failure path. Recipients: the sender only.
2. Targeted fan-out: `hub::playlist::run_resolve_job` routes a failed resolve
   result (`room:error internal`) through `FanoutEvent::room_target(room,
   actor, …)`; when no actor is known the event goes to the room. Recipients:
   the actor's sockets, else the room.

```mermaid
sequenceDiagram
    participant C as Client
    participant R as Router
    participant H as Handler
    C->>R: any message
    alt bucket denied
        R-->>C: room:error rate_limited + retryAfterMs
    else gate denied
        R-->>C: room:error unauthorized
    else handler refusal
        H-->>C: room:error code (sender only)
    end
```

### Codes

See the table in [README.md](README.md). `code` is always present; `reason`
only on resolver/preview failures (`ssrf_blocked`, `resolve_failed`,
`preview_timeout`); `retryAfterMs` only on `rate_limited`.

### Client reaction

Two subscriptions run in parallel:

- `useRoomErrorToast` (`web/src/composables/useRoomErrorToast.ts`) shows one
  bottom-centre toast per frame: `rate_limited` renders "Too many actions; slow
  down a moment." plus the retry wait in seconds; other codes render as a
  capitalised sentence with underscores turned into spaces. `room_not_found`
  also calls an optional `onRoomMissing`.
- Feature owners (`usePlaylist`, `useRoomSecurity`) also listen and attribute a
  frame to their in-flight request when one is pending (`previewPending`,
  `settingsPending`), instead of only toasting.

The `Player`, `Control`, and `Embed` pages render `room:error` inline
(`message.message`, which is `undefined` on the wire — the payload carries
`code`/`reason`, so these pages show "Room error." and log the outcome).
