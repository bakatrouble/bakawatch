# WebSocket envelope and client messages

Files: `crates/schema/src/ws/mod.rs`, `crates/schema/src/ws/envelope.rs`,
`crates/schema/src/ws/client/mod.rs`,
`crates/schema/src/ws/client/message.rs`,
`crates/schema/src/ws/client/media.rs`,
`crates/schema/src/ws/client/signal.rs`.

## `ws/mod.rs`

Re-exports: `MessageKind`, `PlaylistPreviewMessage`,
`media::{AbrPublishMessage, LocalMediaChunkMessage, LocalMediaReadyMessage,
ViewerRemintMessage}`, `ClientMessage`, `signal::{LocalMediaSignalMessage,
SignalBody, SignalType}`, `Envelope`, `server::media::{LocalMediaReadMessage,
LocalMediaReadyReplyMessage, LocalMediaSignalReceiveMessage}`, `ServerMessage`.

The wire envelope is flat: `{type, requestId?, sourceUserId?, …fields inline}`.
Every struct in this module models one message exactly that way. S2C events
that carry a nested `payload` model it as an ordinary typed field.

`asyncapi_root()` is an empty, never-called function whose doc comment holds
the `@asyncapi` block (title `bakawatch WebSocket API`, one server `homelab`
with `host: 127.0.0.1:3000`, protocol `ws`). It exists so `build.rs` can find
the root block.

## `Envelope` (`ws/envelope.rs`)

Wire shape (camelCase):

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `request_id` | `requestId` | yes, omitted when `None` | Client-supplied dedupe id |
| `room_id` | `roomId` | yes, omitted when `None` | Room slug the message targets; lenient decode (`opt_string_lenient`), so a wrongly typed value reads as absent and the socket's joined room applies |
| `source_user_id` | `sourceUserId` | yes, omitted when `None` | Sender identity when present |

Methods:

* `room_slug() -> Option<String>` — trims and drops empty strings.
* `source_user() -> Option<String>` — same for the sender id.

### Lenient decoders (crate-private)

| Function | Rule |
| --- | --- |
| `opt_string_lenient` | Anything that is not a string reads as absent |
| `opt_finite_lenient` | Anything that is not a JSON number reads as absent |
| `opt_opt_string` | Three-state: absent → `None`; explicit `null` → `Some(None)` (clear); string → `Some(Some(_))` |
| `opt_bool_lenient` | Anything that is not a bool reads as absent |

These exist so one malformed optional field never fails the whole envelope.
They are `pub(crate)`: only this crate may use them.

## `ClientMessage` (`ws/client/message.rs`)

```rust
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type")]
#[serde(rename_all = "camelCase")]
pub enum ClientMessage { ... }
```

24 variants, one per wire `type`. Unknown `type` values fail the parse and the
transport answers `invalid_payload`.

| Variant | Wire `type` | Inner struct | Rate-limit bucket |
| --- | --- | --- | --- |
| `RoomJoin` | `room:join` | `RoomJoinMessage` | none |
| `RoomDelete` | `room:delete` | `RoomDeleteMessage` | none |
| `PlaybackPlay` | `playback:play` | `PlaybackPlayMessage` | `PlaybackToggle` |
| `PlaybackPause` | `playback:pause` | `PlaybackPauseMessage` | `PlaybackToggle` |
| `PlaybackSeek` | `playback:seek` | `PlaybackSeekMessage` | `PlaybackSeek` |
| `PlaybackRate` | `playback:rate` | `PlaybackRateMessage` | none |
| `PlaybackLoopVideo` | `playback:loop:video` | `PlaybackLoopVideoMessage` | none |
| `SponsorBlockCancel` | `sponsorblock:cancel` | `SponsorCancelMessage` | none |
| `SponsorBlockUndo` | `sponsorblock:undo` | `SponsorUndoMessage` | none |
| `PlaylistSelect` | `playlist:select` | `PlaylistSelectMessage` | none |
| `PlaylistAdvance` | `playlist:advance` | `PlaylistAdvanceMessage` | none |
| `PlaylistItemError` | `playlist:item:error` | `PlaylistItemErrorMessage` | none |
| `PlaylistItemDuration` | `playlist:item:duration` | `PlaylistItemDurationMessage` | none |
| `PlaylistItemTitle` | `playlist:item:title` | `PlaylistItemTitleMessage` | none |
| `PlaylistPreview` | `playlist:preview` | `PlaylistPreviewMessage` | `PlaylistPreview` |
| `ParticipantUpdate` | `participant:update` | `ParticipantUpdateMessage` | `ParticipantUpdate` |
| `SeekPreview` | `seek:preview` | `SeekPreviewMessage` | `SeekPreview` |
| `CursorPoint` | `cursor:point` | `CursorPointMessage` | `CursorPoint` |
| `ViewerMediaPreferences` | `viewer:media:preferences` | `ViewerMediaPreferencesMessage` | none |
| `LocalMediaChunk` | `local-media:chunk` | `LocalMediaChunkMessage` | none |
| `LocalMediaReady` | `local-media:ready` | `LocalMediaReadyMessage` | none |
| `LocalMediaAbrPublish` | `local-media:abr:publish` | `AbrPublishMessage` | none |
| `ViewerRemint` | `viewer:remint` | `ViewerRemintMessage` | none |
| `LocalMediaSignal` | `local-media:webrtc:signal` | `LocalMediaSignalMessage` | `WebrtcSignal` |

`local-media:chunk` is the only variant without the shared envelope: its
`requestId` doubles as the parked-read id, is required, and it carries no room.

### Methods

| Method | Returns | Notes |
| --- | --- | --- |
| `message_type()` | `&'static str` | Wire name, for telemetry and the mutation gate |
| `request_id()` | `Option<&str>` | Chunk variant returns its required id; others read the envelope |
| `room_slug()` | `Option<String>` | Chunk variant returns `None` |
| `source_user_id()` | `Option<String>` | Same trim/empty rules as `Envelope::source_user`; chunk reads its own field |
| `rate_limit_kind()` | `Option<MessageKind>` | Bucket table above; `room:join` has none |

Observed doc-comment artifact: the `PlaylistSelect` variant carries both
`/// Set the playlist loop mode.` and `/// Select an item ...`. The second line
describes behaviour; the first is stale.

### `MessageKind` and bucket sizes (`ws/client/mod.rs`)

| Variant | Documented budget |
| --- | --- |
| `SeekPreview` | 480 per 24 s |
| `PlaybackSeek` | 60 per 6 s (10/s sustained) |
| `PlaybackToggle` | `playback:play` and `playback:pause` share one bucket (one toggle gesture) |
| `ParticipantUpdate` | 30 per 15 s |
| `CursorPoint` | 60 cells, one per 50 ms (20/s sustained) |
| `WebrtcSignal` | 60 cells per 20 s, 4 cells per message |
| `PlaylistPreview` | 30 per minute |

The bucket arithmetic lives outside this crate; only the kind is defined here.

### Typed command converters (`ws/client/mod.rs`)

* `playback_command_from_message(&ClientMessage) -> Result<PlaybackCommand, PlaybackError>`
  maps the seven playback variants to `PlaybackCommand` and calls
  `check_command`; any other variant is `PlaybackError::InvalidPayload`.
* `playlist_command_from_message(&ClientMessage) -> Result<PlaylistCommand, serde_json::Error>`
  maps the five playlist variants; any other variant is a custom decode error
  ("not a playlist command").

### `PlaylistPreviewMessage`

Wire type `playlist:preview` (pinned by the `@openapi` `const`). Fields:
`type`, flattened `Envelope`, `url: String` (playlist URL to enumerate).
SSRF-gated; 30/min per room+user. The record is stored under
`playlist:preview:{previewId}` (TTL 900 s) and answered with
`playlist:preview:result` on the sender's socket only.

## Client media messages (`ws/client/media.rs`)

### `LocalMediaChunkMessage` — `local-media:chunk`

Provider answer to a parked `local-media:read`. Deliberately not on the shared
envelope.

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no (default `""`) | `local-media:chunk` |
| `request_id` | `requestId` | no | Parked read this answers; doubles as the dedupe id |
| `source_user_id` | `sourceUserId` | yes | Sender |
| `local_media_id` | `localMediaId` | yes | JSON form only |
| `data` | `data` | yes | Raw bytes, base64, JSON form only |
| `error` | `error` | yes | Provider failure for this request |

Binary fast path: `u32 BE id-len || requestId || raw bytes`. Late or unknown
`requestId`s are dropped silently.

### `LocalMediaReadyMessage` — `local-media:ready`

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no | `local-media:ready` |
| envelope | flat | — | `requestId`, `roomId`, `sourceUserId` |
| `local_media_id` | `localMediaId` | no | Provider's id |
| `name` | `name` | yes | Display name |
| `size_bytes` | `sizeBytes` | yes | Bytes |
| `content_type` | `contentType` | yes | MIME |
| `ready` | `ready` | yes | `false` unmarks the provider; default semantics `true` |

### `AbrPublishMessage` — `local-media:abr:publish`

Fields: `type`, envelope, `parentLocalMediaId`, `durationSec: f64`,
`variants: Vec<AbrVariant>` (1–8 renditions). The sender must own the parent
meta. Success fans out `room:snapshot` and replies S2C `local-media:ready` for
the parent.

### `ViewerRemintMessage` — `viewer:remint`

Fields: `type` and the flattened envelope only. Answers
`session:capabilities` with a fresh `viewerToken` on the sender's socket.

## Client signaling (`ws/client/signal.rs`)

### `SignalBody`

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `signal_type` | `type` | no | `offer` / `answer` / `ice` / `hangup` (`SignalType`, lowercase) |
| `sdp` | `sdp` | yes | SDP blob |
| `candidate` | `candidate` | yes | ICE candidate |
| `sdp_mid` | `sdpMid` | yes | ICE media id |
| `sdp_mline_index` | `sdpMLineIndex` | yes | ICE media index; note the non-standard `MLine` capitalization |

### `SignalType`

`#[serde(rename_all = "lowercase")]`: `offer`, `answer`, `ice`, `hangup`.

### `LocalMediaSignalMessage` — `local-media:webrtc:signal`

Fields: `type`, envelope, `localMediaId: String`,
`targetUserId: String` (must be in the same room), `signal: SignalBody`.

Signaling is never gated, so a guest viewer can offer/answer the provider. The
message is validated and forwarded to the target user's sockets only; the
sender gets a reply only on rejection. Unknown C2S fields are stripped when the
S2C echo is rebuilt.

### Bounds on the signal body

Not encoded in the type; enforced by the handler in
`crates/ws/src/signal.rs` (`SDP_MAX_LEN = 256 KiB`, `CANDIDATE_MAX_LEN = 8 KiB`,
`sdpMid` at most 64 chars, `sdpMLineIndex` 0–64).
