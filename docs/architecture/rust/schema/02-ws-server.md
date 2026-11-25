# Server-to-client messages

Files: `crates/schema/src/ws/server/mod.rs`,
`crates/schema/src/ws/server/message.rs`,
`crates/schema/src/ws/server/media.rs`.

`ServerMessage` is serialize-only: the inner structs own the `type` field, so a
tagged round-trip would erase it on decode. Emitters build a variant through a
constructor and serialize with `into_value`/`into_text`, so the emitted JSON
matches the AsyncAPI schema by construction instead of an ad hoc `json!`
literal.

## `ServerMessage` (`server/message.rs`)

```rust
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type")]
#[serde(rename_all = "camelCase")]
pub enum ServerMessage { ... }
```

14 variants:

| Variant | Wire `type` | Inner struct | Carries `roomId` |
| --- | --- | --- | --- |
| `RoomSnapshot` | `room:snapshot` | `Box<RoomSnapshotMessage>` | yes |
| `RoomControl` | `room:control` | `RoomControlMessage` | yes |
| `RoomDeleted` | `room:deleted` | `RoomDeletedMessage` | yes |
| `RoomKicked` | `room:kicked` | `RoomKickedMessage` | yes |
| `RoomJoinRejected` | `room:join:rejected` | `RoomJoinRejectedMessage` | payload only |
| `AdmissionChanged` | `room:admission:changed` | `AdmissionChangedMessage` | yes |
| `SessionCapabilities` | `session:capabilities` | `SessionCapabilitiesMessage` | yes |
| `SessionClock` | `session:clock` | `SessionClockMessage` | no |
| `PresenceBatch` | `presence:batch` | `PresenceBatchMessage` | yes |
| `RoomError` | `room:error` | `RoomErrorMessage` | no |
| `PreviewResult` | `playlist:preview:result` | `PreviewResultMessage` | no |
| `LocalMediaRead` | `local-media:read` | `LocalMediaReadMessage` | yes |
| `LocalMediaReadyReply` | `local-media:ready` | `LocalMediaReadyReplyMessage` | yes |
| `LocalMediaSignalReceive` | `local-media:webrtc:signal` | `LocalMediaSignalReceiveMessage` | yes |

`RoomRenamedMessage` (`room:renamed`) is defined in
`shared/room/notices/lifecycle.rs` but is **not** a `ServerMessage` variant.
The realtime dispatcher emits it directly as a raw `Value`: `room_renamed_event`
in `crates/realtime/src/dispatch/s2c.rs`.

### Constructors

| Constructor | Builds |
| --- | --- |
| `room_snapshot(state, youtube_iframe_default, permanent)` | `room:snapshot` via `snapshot_payload` |
| `room_snapshot_with(room_id, payload)` | `room:snapshot` from a built projection |
| `room_control_structure(state)` | `room:control` with the join/ticker shape |
| `room_control_playback(state, server_wall_now_ms)` | `room:control` with the playback shape |
| `room_deleted(room_id)` | `room:deleted` |
| `room_kicked(room_id)` | `room:kicked` |
| `join_rejected(reason, room_id: Option<&str>)` | `room:join:rejected`; `roomId` null when unresolved |
| `admission_changed(state)` | `room:admission:changed` from the public view |
| `capabilities(room_id, user_id, role, viewer_token)` | `session:capabilities` |
| `session_clock(server_now_ms, rtt_ms)` | `session:clock` |
| `presence_batch(room_id, entries)` | `presence:batch` |
| `room_error(code, retry_after_ms)` | `room:error` (no reason) |
| `room_error_with_reason(code, reason)` | `room:error` (reason set) |
| `preview_result(preview_id, truncated, total_count, entries)` | `playlist:preview:result` |
| `local_media_read(room_id, request_id, target_user_id, local_media_id, start, end)` | `local-media:read` |
| `local_media_ready_reply(room_id, local_media_id)` | `local-media:ready` (stored-ABR reply) |
| `local_media_signal_receive(room_id, from_user_id, local_media_id, signal)` | `local-media:webrtc:signal` |

### Accessors

| Method | Behaviour |
| --- | --- |
| `message_type() -> &'static str` | Returns the inner struct's `TYPE` constant |
| `room_id() -> Option<&str>` | `None` for `RoomJoinRejected`, `SessionClock`, `RoomError`, `PreviewResult`; `Some` otherwise |
| `into_value(self) -> Value` | `serde_json::to_value(self).unwrap_or(Value::Null)` |
| `into_text(self) -> String` | `into_value().to_string()` |

`SessionClock` never carries a `requestId` (the client applies an NTP-style
correction per pong).

## Server media messages (`server/media.rs`)

### `LocalMediaReadMessage` — `local-media:read`

Ask the provider for `[start, end]` of a local file. Fully flat, no nested
`payload`.

| Field | JSON | Notes |
| --- | --- | --- |
| `msg_type` | `type` | `local-media:read` |
| `room_id` | `roomId` | Room the read belongs to |
| `request_id` | `requestId` | Parked read id; doubles as dedupe id |
| `target_user_id` | `targetUserId` | Owner socket this addresses; other members ignore it |
| `local_media_id` | `localMediaId` | Provider's id |
| `start` | `start` | First byte wanted (inclusive), `u64` |
| `end` | `end` | Last byte wanted (inclusive), `u64` |

`TYPE = "local-media:read"`; `new(...)` fills every field.

### `LocalMediaReadyReplyMessage` — `local-media:ready`

Stored-ABR reply for a parent file, sent to the publishing provider; the room
learns new renditions through `room:snapshot`.

| Field | JSON | Notes |
| --- | --- | --- |
| `msg_type` | `type` | `local-media:ready` |
| `room_id` | `roomId` | |
| `local_media_id` | `localMediaId` | Parent id the ABR record was stored on |
| `ready` | `ready` | Always `true` (`new` hardcodes it) |

### `LocalMediaSignalReceiveMessage` — `local-media:webrtc:signal`

Forwarded P2P signal, rebuilt from validated C2S fields with the sender as
`fromUserId`; unknown C2S fields are stripped. Delivered to the target user's
sockets only.

| Field | JSON | Notes |
| --- | --- | --- |
| `msg_type` | `type` | `local-media:webrtc:signal` |
| `room_id` | `roomId` | Room both peers share |
| `local_media_id` | `localMediaId` | Media the session bootstraps |
| `from_user_id` | `fromUserId` | Signaling sender |
| `signal` | `signal` | `SignalBody` |

All three structs derive `Serialize` and `Deserialize`; the server only emits
them.
