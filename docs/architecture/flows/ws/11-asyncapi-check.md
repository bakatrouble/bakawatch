# Cross-check: message inventory vs `src/docs/asyncapi.yaml`

> **Status:** this page records the drift found before the spec fix in commit `0d22ab5`, which corrected the description and security mismatches and documented `GET /api/thumbnails/{key}` (34 paths now). See [findings.md](../../findings.md).


The AsyncAPI document is generated at build time by `build.rs` (oas-forge,
`OutputKind::AsyncApi`) from the `@asyncapi` / `@channel` / `@send` / `@receive`
doc comments in `crates/schema` and `crates/realtime` / `crates/ws` /
`crates/media`, and written to `src/docs/asyncapi.yaml` (committed). So the
document is an output of the same code it should describe; the check below is
against the checked-in output.

## Method

Names were extracted from the document and from the code, then compared as
sets:

- document: `components.messages` keys + their `name:` wire names; operations
  under `operations` with `action` and the channel message they reference; the
  `channels.api_ws.messages` map.
- code: `#[serde(rename = ...)]` on every variant of `ClientMessage`
  (`crates/schema/src/ws/client/message.rs`) and `ServerMessage`
  (`crates/schema/src/ws/server/message.rs`), plus `room:renamed`, which is
  emitted from `RoomRenamedMessage` without a `ServerMessage` variant.

```text
document: 39 component messages, 37 distinct wire names, 39 operations
          (24 send, 15 receive), 39 channel entries, 75 schemas
code:     24 ClientMessage variants, 14 ServerMessage variants,
          15 distinct S2C names with room:renamed
result:   C2S set == send set                       (exact, 24/24)
          S2C set == receive set                    (exact, 15/15)
          all wire names == union of both sets      (exact, 37/37)
```

No message type is missing from either side. Two wire names appear once per
direction:

- `local-media:ready`: `LocalMediaReady` (C2S) and `LocalMediaReadyReply` (S2C).
- `local-media:webrtc:signal`: `LocalMediaSignal` (C2S) and
  `LocalMediaSignalReceive` (S2C).

## Document entries

| Component key | Wire name | Direction (`action`) | Code side |
| --- | --- | --- | --- |
| AbrPublish | `local-media:abr:publish` | send | `ClientMessage::LocalMediaAbrPublish` |
| AdmissionChanged | `room:admission:changed` | receive | `ServerMessage::AdmissionChanged` |
| CursorPoint | `cursor:point` | send | `ClientMessage::CursorPoint` |
| LocalMediaChunk | `local-media:chunk` | send | `ClientMessage::LocalMediaChunk` |
| LocalMediaRead | `local-media:read` | receive | `ServerMessage::LocalMediaRead` |
| LocalMediaReady | `local-media:ready` | send | `ClientMessage::LocalMediaReady` |
| LocalMediaReadyReply | `local-media:ready` | receive | `ServerMessage::LocalMediaReadyReply` |
| LocalMediaSignal | `local-media:webrtc:signal` | send | `ClientMessage::LocalMediaSignal` |
| LocalMediaSignalReceive | `local-media:webrtc:signal` | receive | `ServerMessage::LocalMediaSignalReceive` |
| ParticipantUpdate | `participant:update` | send | `ClientMessage::ParticipantUpdate` |
| PlaybackLoopVideo | `playback:loop:video` | send | `ClientMessage::PlaybackLoopVideo` |
| PlaybackPause | `playback:pause` | send | `ClientMessage::PlaybackPause` |
| PlaybackPlay | `playback:play` | send | `ClientMessage::PlaybackPlay` |
| PlaybackRate | `playback:rate` | send | `ClientMessage::PlaybackRate` |
| PlaybackSeek | `playback:seek` | send | `ClientMessage::PlaybackSeek` |
| PlaylistAdvance | `playlist:advance` | send | `ClientMessage::PlaylistAdvance` |
| PlaylistItemDuration | `playlist:item:duration` | send | `ClientMessage::PlaylistItemDuration` |
| PlaylistItemError | `playlist:item:error` | send | `ClientMessage::PlaylistItemError` |
| PlaylistItemTitle | `playlist:item:title` | send | `ClientMessage::PlaylistItemTitle` |
| PlaylistPreview | `playlist:preview` | send | `ClientMessage::PlaylistPreview` |
| PlaylistSelect | `playlist:select` | send | `ClientMessage::PlaylistSelect` |
| PresenceBatch | `presence:batch` | receive | `ServerMessage::PresenceBatch` |
| PreviewResult | `playlist:preview:result` | receive | `ServerMessage::PreviewResult` |
| RoomControl | `room:control` | receive | `ServerMessage::RoomControl` |
| RoomDelete | `room:delete` | send | `ClientMessage::RoomDelete` |
| RoomDeleted | `room:deleted` | receive | `ServerMessage::RoomDeleted` |
| RoomError | `room:error` | receive | `ServerMessage::RoomError` |
| RoomJoin | `room:join` | send | `ClientMessage::RoomJoin` |
| RoomJoinRejected | `room:join:rejected` | receive | `ServerMessage::RoomJoinRejected` |
| RoomKicked | `room:kicked` | receive | `ServerMessage::RoomKicked` |
| RoomRenamed | `room:renamed` | receive | `RoomRenamedMessage` (no `ServerMessage` variant) |
| RoomSnapshot | `room:snapshot` | receive | `ServerMessage::RoomSnapshot` |
| SeekPreview | `seek:preview` | send | `ClientMessage::SeekPreview` |
| SessionCapabilities | `session:capabilities` | receive | `ServerMessage::SessionCapabilities` |
| SessionClock | `session:clock` | receive | `ServerMessage::SessionClock` |
| SponsorBlockCancel | `sponsorblock:cancel` | send | `ClientMessage::SponsorBlockCancel` |
| SponsorBlockUndo | `sponsorblock:undo` | send | `ClientMessage::SponsorBlockUndo` |
| ViewerMediaPreferences | `viewer:media:preferences` | send | `ClientMessage::ViewerMediaPreferences` |
| ViewerRemint | `viewer:remint` | send | `ClientMessage::ViewerRemint` |

The `SponsorBlockCancel` / `SponsorBlockUndo` component keys wrap the Rust
structs `SponsorCancelMessage` / `SponsorUndoMessage`; the keys differ, the wire
names match.

## Mismatches and deviations

Names, directions and counts match exactly. The following deviations were
found while reading both sides. None of them hides a message type.

### 1. `room:renamed` has no `ServerMessage` variant

`crates/schema/src/ws/server/message.rs` documents itself as "every
server-to-client message, one variant per wire `type`" and its module docs say
every emitter builds a `ServerMessage` and serialises it with `into_value`.
`room:renamed` breaks that: `dispatch::s2c::room_renamed_event` serialises
`RoomRenamedMessage` directly, so the union has 14 variants while the AsyncAPI
document (and the generated web `ServerMessage` union, 15 members) has 15.
Static analysis over `ServerMessage` alone would miss `room:renamed`.

### 2. `action` is inverted relative to the AsyncAPI specification

The document uses `action: send` for messages the **client** sends (the
annotations sit on the receiving handlers as `@send`) and `action: receive` for
messages the **server** sends (`@receive` on the emitters). Per the AsyncAPI
specification, `action` describes the application (the server), so a compliant
reader would take `send` to mean "the server sends". Consumers that trust the
field get the direction backwards; this documentation and
[README.md](README.md) use the document's convention, not the spec's.

### 3. Descriptions that disagree with the code

| Entry | Document says | Code does |
| --- | --- | --- |
| `LocalMediaChunk` (operation `handle_local_chunk`) | "Upload a local file chunk. Binary chunk for a provider-held file, addressed by local media id." | It is the provider's **answer** to a parked `local-media:read` (a download path): the server stores nothing but the block cache, and the binary form carries no media id (only `requestId` + bytes). |
| `RoomDelete` | "Owner or admin only" | The WS gate is owner-only (`gate::can_manage_security`); a site admin who is not the room owner cannot delete over the socket. Admin deletion is `DELETE /api/rooms/{id}`. |
| `PlaylistSelect` (operation `apply_sync_op`) | "Jump the playlist to an item. Reanchors playback at the item start." | Always rejected with `room:error` / `selection_locked`; the queue only moves through `playlist:advance`. |
| `PlaylistAdvance` | "Honors the playlist loop mode when the end is reached." | `playlist::advance::advance` never consults a loop mode and never wraps; the last item is a no-op because it is never removed. |
| `ViewerRemint` | "Ask the provider to re-mint a viewer token." | The viewer asks the **server**; `issue_viewer_capability` mints and the server answers `session:capabilities`. The provider browser is not involved. |
| `LocalMediaReadyReply` (operation `local_media_ready_reply`) | "Confirms the provider registered the announced file." | It confirms that the **ABR record** was stored for a parent file, after `local-media:abr:publish`. The provider's own `local-media:ready` announcement is never answered. |
| `PlaylistPreview` | "Runs resolve and probe" | Runs an SSRF-gated flat enumeration (`--flat-playlist` or the Jellyfin API) and stores a preview record; it does not run the media resolver. |
| `RoomDelete` (description detail) | "fans out room:deleted before the room goes away" | The record is deleted first; `room:deleted` is published afterwards, and the sockets are closed by the transport when they receive it. |

### 4. Two messages share the wire name `local-media:ready`

The channel lists both `LocalMediaReady` and `LocalMediaReadyReply` under the
same `name`. A consumer keying messages by `type` alone cannot tell the
provider announcement from the ABR reply; direction and body shape differ
(`{localMediaId, name?, sizeBytes?, contentType?, ready?}` versus
`{roomId, localMediaId, ready}`).

### 5. The binary `local-media:chunk` form is not modelled

The fast path (`u32 BE id-len || requestId || bytes`) has no AsyncAPI
representation: the document describes only the JSON message. The binary frame
is a valid inbound frame (handled by `binary_frame` → `handle_binary_chunk`) that
an AsyncAPI-driven client would not know how to send.

### 6. Channel-level message count

`channels.api_ws.messages` lists 39 entries (all component message keys). Each
operation references exactly one of them. There is no operation for a binary
frame, so the operation count equals the text-message count.

## Reproducing the check

The extraction used for this document:

```text
components.messages: regex over "components:\n  messages:" until "  schemas:"
operations: regex over "operations:" until "components:"
code C2S:  regex '#\[serde\(rename = "..."\)\]' in ws/client/message.rs
code S2C:  same in ws/server/message.rs, plus "room:renamed"
```

The generated web client (`web/src/realtime/generated/client.ts`, from the same
document) agrees with both: its `ClientMessage` union has 24 members and its
`ServerMessage` union has 15 members (including `room:renamed`), so the web side
knows `room:renamed` while the Rust `ServerMessage` union does not.
