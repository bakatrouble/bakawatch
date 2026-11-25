# Message index

One page listing every message and DTO type defined in `crates/schema`, with
the direction and the wire name. Detail per type is in the linked documents.

## WebSocket client → server (24)

All are variants of `ClientMessage` (`ws/client/message.rs`), decoded by
`#[serde(tag = "type")]`. Every one except `local-media:chunk` flattens the
shared `Envelope` (`requestId`, `roomId`, `sourceUserId`).

| Wire `type` | Struct | File | Doc |
| --- | --- | --- | --- |
| `room:join` | `RoomJoinMessage` | `shared/room/join.rs` | [03](03-shared-room.md) |
| `room:delete` | `RoomDeleteMessage` | `shared/room/join.rs` | [03](03-shared-room.md) |
| `playback:play` | `PlaybackPlayMessage` | `shared/playback/command.rs` | [04](04-shared-playback-playlist.md) |
| `playback:pause` | `PlaybackPauseMessage` | `shared/playback/command.rs` | [04](04-shared-playback-playlist.md) |
| `playback:seek` | `PlaybackSeekMessage` | `shared/playback/command.rs` | [04](04-shared-playback-playlist.md) |
| `playback:rate` | `PlaybackRateMessage` | `shared/playback/command.rs` | [04](04-shared-playback-playlist.md) |
| `playback:loop:video` | `PlaybackLoopVideoMessage` | `shared/playback/command.rs` | [04](04-shared-playback-playlist.md) |
| `sponsorblock:cancel` | `SponsorCancelMessage` | `shared/playback/command.rs` | [04](04-shared-playback-playlist.md) |
| `sponsorblock:undo` | `SponsorUndoMessage` | `shared/playback/command.rs` | [04](04-shared-playback-playlist.md) |
| `playlist:select` | `PlaylistSelectMessage` | `shared/playlist/command.rs` | [04](04-shared-playback-playlist.md) |
| `playlist:advance` | `PlaylistAdvanceMessage` | `shared/playlist/command.rs` | [04](04-shared-playback-playlist.md) |
| `playlist:item:error` | `PlaylistItemErrorMessage` | `shared/playlist/command.rs` | [04](04-shared-playback-playlist.md) |
| `playlist:item:duration` | `PlaylistItemDurationMessage` | `shared/playlist/command.rs` | [04](04-shared-playback-playlist.md) |
| `playlist:item:title` | `PlaylistItemTitleMessage` | `shared/playlist/command.rs` | [04](04-shared-playback-playlist.md) |
| `playlist:preview` | `PlaylistPreviewMessage` | `ws/client/mod.rs` | [01](01-ws-envelope-client.md) |
| `participant:update` | `ParticipantUpdateMessage` | `shared/room/presence.rs` | [03](03-shared-room.md) |
| `seek:preview` | `SeekPreviewMessage` | `shared/room/presence.rs` | [03](03-shared-room.md) |
| `cursor:point` | `CursorPointMessage` | `shared/room/presence.rs` | [03](03-shared-room.md) |
| `viewer:media:preferences` | `ViewerMediaPreferencesMessage` | `shared/room/presence.rs` | [03](03-shared-room.md) |
| `local-media:chunk` | `LocalMediaChunkMessage` | `ws/client/media.rs` | [01](01-ws-envelope-client.md) |
| `local-media:ready` | `LocalMediaReadyMessage` | `ws/client/media.rs` | [01](01-ws-envelope-client.md) |
| `local-media:abr:publish` | `AbrPublishMessage` | `ws/client/media.rs` | [01](01-ws-envelope-client.md) |
| `viewer:remint` | `ViewerRemintMessage` | `ws/client/media.rs` | [01](01-ws-envelope-client.md) |
| `local-media:webrtc:signal` | `LocalMediaSignalMessage` | `ws/client/signal.rs` | [01](01-ws-envelope-client.md) |

Signal body types: `SignalBody { type: SignalType, sdp?, candidate?, sdpMid?,
sdpMLineIndex? }`, `SignalType = offer|answer|ice|hangup`.

## WebSocket server → client (14 in the enum, 1 emitted outside it)

All `ServerMessage` variants (`ws/server/message.rs`) are serialized only.

| Wire `type` | Struct | Envelope shape | Doc |
| --- | --- | --- | --- |
| `room:snapshot` | `RoomSnapshotMessage` | `{type, roomId, payload}` | [03](03-shared-room.md) |
| `room:control` | `RoomControlMessage` | `{type, roomId, payload}` (untagged: structure or playback) | [03](03-shared-room.md) |
| `room:deleted` | `RoomDeletedMessage` | `{type, roomId, payload}` | [03](03-shared-room.md) |
| `room:kicked` | `RoomKickedMessage` | `{type, roomId, payload}` | [03](03-shared-room.md) |
| `room:join:rejected` | `RoomJoinRejectedMessage` | `{type, payload}` | [03](03-shared-room.md) |
| `room:admission:changed` | `AdmissionChangedMessage` | `{type, roomId, payload}` | [03](03-shared-room.md) |
| `session:capabilities` | `SessionCapabilitiesMessage` | `{type, roomId, payload}` | [03](03-shared-room.md) |
| `session:clock` | `SessionClockMessage` | `{type, payload}` | [03](03-shared-room.md) |
| `presence:batch` | `PresenceBatchMessage` | `{type, roomId, payload}` | [03](03-shared-room.md) |
| `room:error` | `RoomErrorMessage` | `{type, payload}` | [03](03-shared-room.md) |
| `playlist:preview:result` | `PreviewResultMessage` | `{type, previewId, truncated, totalCount, entries}` | [04](04-shared-playback-playlist.md) |
| `local-media:read` | `LocalMediaReadMessage` | `{type, roomId, requestId, targetUserId, localMediaId, start, end}` | [02](02-ws-server.md) |
| `local-media:ready` | `LocalMediaReadyReplyMessage` | `{type, roomId, localMediaId, ready}` | [02](02-ws-server.md) |
| `local-media:webrtc:signal` | `LocalMediaSignalReceiveMessage` | `{type, roomId, localMediaId, fromUserId, signal}` | [02](02-ws-server.md) |
| `room:renamed` (outside the enum) | `RoomRenamedMessage` | `{type, roomId, payload: {roomId, nextRoomId}}` | [03](03-shared-room.md) |

`room:renamed` is emitted by `room_renamed_event` in
`crates/realtime/src/dispatch/s2c.rs` as a raw `Value`; the other 14 go through
`ServerMessage`.

S2C message types have a `TYPE` constant used by
`ServerMessage::message_type()`, except the notice structs, whose `TYPE`
constants are also defined.

## HTTP request/response/query types (46)

Shared: `AnonymousIdentity` (`http/mod.rs`).

| Type | Kind | Endpoint(s) | Doc |
| --- | --- | --- | --- |
| `Credentials` (`RegisterRequest`, `LoginRequest`) | request | `POST /api/auth/register`, `POST /api/auth/login` | [06](06-http-dtos.md) |
| `AuthUser` | response | register `201`, login `200` | [06](06-http-dtos.md) |
| `LogoutResponse` | response | `POST /api/auth/logout` | [06](06-http-dtos.md) |
| `DeleteAccountRequest` | request | `DELETE /api/account` | [06](06-http-dtos.md) |
| `DeleteAccountResponse` | response | `DELETE /api/account` | [06](06-http-dtos.md) |
| `DisplayNameBody` (`DisplayNameRequest`, `DisplayNameResponse`) | request + response | `POST /api/account/display-name` | [06](06-http-dtos.md) |
| `MeUser` | response block | `GET /api/me` | [06](06-http-dtos.md) |
| `AuthPolicy` | response | `GET /api/auth/policy` | [06](06-http-dtos.md) |
| `MeResponse` | response | `GET /api/me` | [06](06-http-dtos.md) |
| `CallbackQuery` | query | `GET /api/auth/oidc/callback` | [06](06-http-dtos.md) |
| `ProviderSelect` | query/body | `DELETE /api/auth/oidc/link` | [06](06-http-dtos.md) |
| `UnlinkResponse` | response | `DELETE /api/auth/oidc/link` | [06](06-http-dtos.md) |
| `PasswordRequest` | request | `POST /api/account/password` | [06](06-http-dtos.md) |
| `AdminRoomRow` | response row | `GET /api/admin/rooms` | [06](06-http-dtos.md) |
| `AdminRoomsResponse` | response | `GET /api/admin/rooms` | [06](06-http-dtos.md) |
| `AdminUserRow` | response row | `GET /api/admin/users`, `PATCH /api/admin/users/{uid}` | [06](06-http-dtos.md) |
| `ListQuery` | query | `GET /api/admin/users` | [06](06-http-dtos.md) |
| `PatchUser` | request | `PATCH /api/admin/users/{uid}` | [06](06-http-dtos.md) |
| `CheckSuccess` | response | `POST /api/media/check` | [06](06-http-dtos.md) |
| `CheckFailure` | response | `POST /api/media/check` | [06](06-http-dtos.md) |
| `MediaCheckBody` | request | `POST /api/media/check` | [06](06-http-dtos.md) |
| `HlsQuery` | query | `GET /api/media/local/{id}/hls`, `.../hls/{variantId}` | [06](06-http-dtos.md) |
| `LocalQuery` | query | `GET`/`HEAD /api/media/local/{id}` | [06](06-http-dtos.md) |
| `ParticipantRoleRequest` | request | `PUT /api/rooms/{id}/participants/{userId}/role` | [06](06-http-dtos.md) |
| `ParticipantKickRequest` | request | `POST /api/rooms/{id}/participants/{userId}/kick` | [06](06-http-dtos.md) |
| `DeleteRequest` | request | `DELETE /api/rooms/{id}` | [06](06-http-dtos.md) |
| `CurrentItem` | response block | `GET /api/me/rooms` | [06](06-http-dtos.md) |
| `MyRoomRow` | response row | `GET /api/me/rooms` | [06](06-http-dtos.md) |
| `MyRoomsResponse` | response | `GET /api/me/rooms` | [06](06-http-dtos.md) |
| `AddUrlRequest` | request | `POST /api/rooms/{id}/playlist/items` | [06](06-http-dtos.md) |
| `AddLocalRequest` | request | `POST /api/rooms/{id}/playlist/items/local` | [06](06-http-dtos.md) |
| `RenameRequest` | request | `PATCH /api/rooms/{id}/playlist/items/{itemId}` | [06](06-http-dtos.md) |
| `MoveRequest` | request | `POST /api/rooms/{id}/playlist/items/{itemId}/move` | [06](06-http-dtos.md) |
| `ImportRequest` | request | `POST /api/rooms/{id}/playlist/import` | [06](06-http-dtos.md) |
| `PlaylistAuthBody` | request | `DELETE .../items/{itemId}`, `POST .../items/{itemId}/retry` | [06](06-http-dtos.md) |
| `PlaylistStateResponse` | response | playlist mutations | [06](06-http-dtos.md) |
| `ImportResponse` | response | `POST /api/rooms/{id}/playlist/import` | [06](06-http-dtos.md) |
| `RoomSettingsPatch` | request | `PATCH /api/rooms/{id}/settings` | [06](06-http-dtos.md) |
| `ProblemBody` (`OwnedRoomsProblem`) | response | every error response, `application/problem+json` | [06](06-http-dtos.md) |
| `LimitRejections` | response block | `GET /api/health` | [06](06-http-dtos.md) |
| `RateLimitLimits` | response block | `GET /api/health` | [06](06-http-dtos.md) |
| `RateLimitSnapshot` | response block | `GET /api/health` | [06](06-http-dtos.md) |
| `YtDlpMetricsBody` | response block | `GET /api/health` | [06](06-http-dtos.md) |
| `HealthYtDlp` | response block | `GET /api/health` | [06](06-http-dtos.md) |
| `HealthResponse` | response | `GET /api/health` (`200` up, `503` Valkey down) | [06](06-http-dtos.md) |
| `ReadyResponse` | response | `GET /api/ready` | [06](06-http-dtos.md) |

HTTP bodies also reuse shared WS types: `RoomStateView` (`PlaylistStateResponse`),
`ImportOutcome` (`ImportResponse`), `SponsorBlockPatch`
(`RoomSettingsPatch`), plus `Role`, `OwnerKind`, `PlaybackMode`, `Playback`.

## Not on the wire: `AccountView` (`account.rs`)

The store's outward account shape. Not serde-serialisable and not used by any
HTTP or WS body; it exists so `bakawatch-auth` and the routes can read account
fields without the password hash.

| Field | Type | Notes |
| --- | --- | --- |
| `uid` | `String` | Random id; the `user:{uid}` key suffix |
| `username` | `String` | As registered, case preserved |
| `display_name` | `Option<String>` | `null` when unset |
| `site_role` | `String` | `user` or `admin` |
| `disabled` | `bool` | Disabled accounts cannot log in |
| `has_password` | `bool` | Replaces the PHC string; callers ask only "is a local password set?" |
| `created_at` | `String` | Unix seconds as a string |

The store keeps its own row struct (`StoredAccount`) and projects it into this
view with `StoredAccount::into_view`.

## Validation owned by this crate vs elsewhere

| Rule | Where enforced |
| --- | --- |
| Enum spellings (`Role`, `OwnerKind`, `LoopMode`, `SponsorMode`, `AdvanceReason`, `SignalType`, `SessionKind`, `PlaybackMode`) | serde in this crate |
| Three-state / lenient optional decoders | `ws/envelope.rs` and `http/rooms.rs::opt_opt` |
| Playback position and rate bounds | `shared/playback/command.rs::check_command` |
| Username charset/length (3–32) | `crates/auth/src/local/mod.rs::validate_username` |
| Password minimum | `bakawatch-auth` (`effective_password_min`), reflected by `AuthPolicy` |
| Display-name 64 chars, no control characters | API route `account_display` |
| Admin list limit 50/200 clamp, `siteRole` values | `crates/api/src/routes/admin.rs` |
| Media-check URL length 2048 | `crates/api/src/routes/media_check.rs` |
| `vt`/`uid` required on media routes | `crates/api/src/routes/local_range.rs`, `local_hls.rs` |
| WebRTC signal body bounds | `crates/ws/src/signal.rs` |
| Playlist item/entry limits, SSRF, membership | `bakawatch-realtime` / `bakawatch-media` |
| Room record field backfill (`serde(default)`) | types in `room/state.rs`, `room/split.rs` |
