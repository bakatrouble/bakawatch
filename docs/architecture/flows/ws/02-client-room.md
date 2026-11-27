# Client → server: room lifecycle

Sources: `crates/schema/src/shared/room/join.rs`,
`crates/ws/src/inbound/join.rs`, `crates/ws/src/inbound/mod.rs`,
`crates/realtime/src/dispatch/{join,join_core,store_join}.rs`,
`crates/realtime/src/hub/local_media.rs`,
`crates/realtime/src/room/lifecycle/admission/**`
(creation and deletion are REST: [`flows/http/rooms.md`](../http/rooms.md)),
`crates/schema/src/room/rules/gate.rs`,
`crates/store/src/repos/live/mod.rs`.

## `room:join`

Direction: client → server. AsyncAPI message `RoomJoin`
(`action: send`), operation `handle_join`.

### Wire shape

Flat `room:join` (all envelope meta fields are camelCase and optional):

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"room:join"` | discriminator |
| `requestId` | string? | dedupe id |
| `roomId` | string | target room; required. A join never creates: a room that is not live is refused with `room_not_found` |
| `sourceUserId` | string? | accepted by the envelope; not used by the join flow |
| `userId` | string? | anonymous identity handle (session users omit it) |
| `userSecret` | string? | anonymous identity secret (stored hashed) |
| `joinPassword` | string? | room password when the room has one |
| `username` | string? | display name; at most 64 characters |
| `sessionKind` | `"room"` \| `"player"` \| `"control"` \| `"embed"` | defaults to `room` |

Unknown fields are ignored by serde (`JoinPayload` has no deny-unknown
attribute). A stale `initialMediaUrl` from an old client is dropped with them.

### Who may send it

Any socket. `room:join` is not in `gate::op_class_for`, so the router never
gates it. It spends one `room:join` bucket cell per `(room, user)` attempt
(see the reject list below). A join only joins: rooms are created with
`POST /api/rooms`, so a reconnect after a delete, or a join naming a missing
slug, is refused and creates nothing.

### Validation

1. Transport parse into `ClientMessage::RoomJoin(RoomJoinMessage)`; a shape
   violation nacks `invalid_payload` at the transport.
2. `join_display_fields_valid(msg.username)` — `username` longer than
   `JOIN_USERNAME_MAX_CHARS` (64 chars) → `room:error` / `invalid_payload`
   (`crates/ws/src/inbound/join.rs`).
3. `parse_join_payload` — a payload that does not decode →
   `room:join:rejected` with `invalid_payload`.
4. `resolve_caller` — an account caller from the session wins; otherwise a
   non-blank `userId` plus a non-empty `userSecret`; anything else →
   `room:join:rejected` / `identity_mismatch`.
5. A blank or absent `roomId` → `room:join:rejected` / `room_not_found`
   (no room id in the reply), with nothing created.

### Handler chain

```mermaid
sequenceDiagram
    participant C as Client
    participant T as "ws::transport::frame"
    participant I as "ws::inbound::join"
    participant B as "hub::backend::RoomBackend"
    participant S as "dispatch::store_join"
    participant ST as "store.live / store.rooms"
    participant R as "RoomRegistry + ticker"
    C->>T: room:join
    T->>I: handle_join(sock, session, msg)
    I->>I: prepare_join (account_session, fill_account_name)
    I->>I: join_display_fields_valid
    I->>B: handle_join(payload, account, WsConfig, now)
    B->>S: handle_join_live
    S->>ST: get_state(room) (missing: room_not_found, nothing written)
    S->>ST: identity_hash / set_identity_hash (anonymous)
    S->>ST: room_state_update -> apply_join -> cas_state
    S-->>I: [room:snapshot, session:capabilities, room:control]
    I->>I: split_join_events + attach_viewer_token
    I-->>C: send_values direct (snapshot, capabilities)
    I->>R: rooms.insert, registry.join, ensure_started
    I->>C: fanout room:control (also to sender)
```

1. `prepare_join` calls `WsState::account_session(session)` (the injected
   `AccountResolver`); an account's `presence_name` fills `username` when the
   client sent none (`fill_account_name`). Anonymous petnames are untouched.
2. `payload = serde_json::to_value(&msg)`; `RoomBackend::handle_join` forwards
   to `store_join::handle_join_live`.
3. `handle_join_live`:
   - `parse_join_payload`; `requested` = trimmed non-empty `roomId`.
   - Blank `requested` → `room:join:rejected` / `room_not_found`.
   - Each named attempt spends one `room:join` cell for `(room, user)`
     (`RoomLimits`); a denied attempt answers `rate_limited` before any
     verify.
   - `join_existing_room`: `store.live.get_state(room)`. A missing room is
     `room:join:rejected` / `room_not_found` (with the room id). No claim, no
     identity row, no SQL row is written.
   - `join_room`:
     - Anonymous caller: `store.live.identity_hash(room, user)` — an existing
       hash must verify (`verify_secret_async`) else `identity_mismatch`; no
       hash means `identity::store_identity` writes one.
     - `check_password` before the CAS (off-thread argon2 verify: no password
       → ok; missing → `password_required`; wrong → `invalid_password`).
     - `room_state_update(room, |state| join_core::apply_join(...))`: the
       verdict is applied only while the stored hash is unchanged; role = `Owner` when
       `caller.user_id() == state.owner_id` else
       `state.room_security.default_join_role`, `join_username` (explicit,
       else the participant's existing name, else a random petname for
       anonymous callers, else none), `add_participant` (inserts the row,
       clears `emptySince`, stamps `updatedAt`). The CAS write bumps
       `revision` and publishes the room-state record.
     - Returns `join_core::join_events`: `room:snapshot`
       (`build_snapshot_value`), `session:capabilities`, `room:control`
       (structure shape).
   - Any store failure returns `[room:error internal]` (fail closed). A
     refusal returns `[room:join:rejected {reason, roomId}]`.
4. `split_join_events` decodes each event through its typed struct: the one
   with `type == "room:snapshot"` sets `room_id` and stays in `direct`; the one
   with `type == "room:control"` becomes the fan-out payload; everything else
   (`session:capabilities`, rejections, errors) stays `direct`.
5. `attach_viewer_token` — when a room id exists, `issue_viewer_capability`
   mints a range-route token for the caller and rewrites the
   `session:capabilities` payload with `viewerToken` (only if the store mints
   successfully; failure leaves the field absent).
6. `send_values(direct)` — `room:snapshot` then `session:capabilities` (or the
   single rejection/error) on the sender's socket only.
7. Rejected (`reply.room_id` is `None`): `log_join_rejection` and return; the
   socket stays joined to nothing.
8. Accepted: `record_join_identity` sets `sock.session_kind`, `sock.role`
   (from the capabilities payload, default `Guest`), `sock.user_id`
   (account uid or `userId`), `sock.caller` (`resolve_caller` on the parsed
   payload with the account).
9. `announce_join`: insert the room into `sock.rooms`, `registry.join(room,
   socket, user_id)`, `ticker::ensure_started(room, hub)` (spawns the 250 ms
   ticker if this is the first join), then publish `room:control` with
   `FanoutEvent::room(room, control)` — the sender receives it via its own
   subscription, after the direct snapshot.

### Store reads and writes

| Path | Operation |
| --- | --- |
| `handle_join_live` | `store.live.get_state` only; a missing room writes nothing |
| `join_room` | `store.live.identity_hash`, `store.live.set_identity_hash` |
| `join_room` | `room_state_update` → `get_state` + `cas_state` (participants, `updatedAt`, revision) |
| `attach_viewer_token` | `issue_viewer_capability` (viewer capability record) |

### Resulting server messages

| Message | Recipients | When |
| --- | --- | --- |
| `room:snapshot` | sender only | accepted join |
| `session:capabilities` (with `viewerToken` when mintable) | sender only | accepted join |
| `room:control` (structure) | room, sender included | accepted join |
| `room:join:rejected` | sender only | `room_not_found`, identity/password refusal, rate limit, unparsable payload |
| `room:error invalid_payload` | sender only | `username` longer than 64 chars |

Reject reasons: `password_required`, `invalid_password`, `room_not_found`,
`invalid_payload`, `identity_mismatch`, `rate_limited`. `rate_limited` is spent
per `(room, user)` before the password verify (`RoomLimits`,
`MessageKind::RoomJoin`, 10 burst, one per 6 s).

### Web client reaction

`RoomSocket.connect(...)` stores the join input and sends it on open
(`web/src/realtime/ws.ts`, `sendJoin`). On the room page
(`web/src/composables/useRoomConnection.ts`):

- `room:snapshot` → `bindings.join.onSnapshotSeen()` (clears the password
  prompt), `snapshotSeen = true`, `feed.onSnapshot` → `room` store
  `onSnapshot` (playlist rows, action log, participants, IFrame flag, display
  name, SponsorBlock settings, control clock baseline). The page adopts a
  slug only when the snapshot names a different one (a rename,
  `adoptRoomId` → `router.replace`).
- `session:capabilities` → role (`owner`/`moderator`/`guest`), `isOwner`,
  `viewerToken` + `userId` stored as the viewer capability used to build
  `/api/media/local/...` sources.
- `room:join:rejected` with `room_not_found` → `useRoomConnection`
  `onJoinRejected` runs the deleted state (toast `This room was deleted.`,
  leave to `/`); the player, embed and control pages show the same text
  inline. No retry is sent.
- `room:join:rejected` otherwise → `useJoinPassword.onJoinRejected`:
  `password_required` / `invalid_password` open the password prompt and
  `retryJoin` re-sends the join with `joinPassword`; anything else falls
  through to the join-error toast. The latch `joinRejected` stops the
  reconnect loop until a snapshot/capabilities frame or a retry clears it.
- `room:snapshot` / `session:capabilities` also clear that latch in
  `RoomSocket.dispatch`.
