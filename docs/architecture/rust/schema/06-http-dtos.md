# HTTP DTOs

Files: `crates/schema/src/http/mod.rs`, `http/account.rs`, `http/admin.rs`,
`http/media.rs`, `http/rooms.rs`, `http/system.rs`.

These are the wire bodies for the routes in `crates/api/src/routes`. The
`@openapi` markers travel with the structs, so the generated document is
unchanged by living in this crate.

## Shared: `AnonymousIdentity` (`http/mod.rs`)

REST mutation bodies nest this for anonymous callers; session-cookie callers
omit it.

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `user_id` | `userId` | yes, omitted when `None` | Ignored when a session is present |
| `user_secret` | `userSecret` | yes, omitted when `None` | Same |

Both optional, so an absent `identity` object and `{}` behave the same.
`id()` / `secret()` return borrowed options.

## Account (`http/account.rs`)

| Type | Endpoint | Wire shape | Notes / validation |
| --- | --- | --- | --- |
| `Credentials` (= `LoginRequest`) | `POST /api/auth/register`, `POST /api/auth/login` | `{username, password}` | Username 3–32 chars, `[a-zA-Z0-9_.-]`, matched case-insensitively; password at least the configured minimum (floor 8). Validation is in `crates/auth/src/local/mod.rs::validate_username` and the password policy, not in serde |
| `AuthUser` | register `201`, login `200` | `{uid, username, siteRole}` | `siteRole` is `user` here; admin is set elsewhere |
| `LogoutResponse` | `POST /api/auth/logout` | `{ok}` | Always `true` on success |
| `DeleteAccountRequest` | `DELETE /api/account` | `{currentPassword?, typedUsername?}` | Password for local accounts; typed username for OIDC-only accounts |
| `DeleteAccountResponse` | `DELETE /api/account` | `{ok}` | |
| `DisplayNameBody` | `POST /api/account/display-name` | `{displayName}` | Trimmed, max 64 chars, no control characters; `null` or blank clears back to the username |
| `MeUser` | `GET /api/me` (user block) | `{id, username, displayName, siteRole}` | `displayName` null when unset |
| `AuthPolicy` | `GET /api/auth/policy` | `{passwordMinLength}` | Configured `AUTH__PASSWORD_MIN_LENGTH`, raised to at least 8 |
| `MeResponse` | `GET /api/me` | `{user, loginMethods, canCreateRooms, canChooseSlug}` | `user` null for anonymous (and disabled) callers; `loginMethods` is `["local"]`, `["oidc"]`, both, or `[]` for an OIDC-only user whose link predates the identities set; `canCreateRooms` is `ALLOW_ANONYMOUS` for anonymous callers; `canChooseSlug` false for anonymous |
| `CallbackQuery` | `GET /api/auth/oidc/callback` (query) | `{code?, state?, error?}` | Either `code` + `state`, or an IdP-side `error`; `state` must equal the pending login's state |
| `ProviderSelect` | `DELETE /api/auth/oidc/link` (`?provider=` or body) | `{provider?}` | Defaults to `oidc` |
| `UnlinkResponse` | `DELETE /api/auth/oidc/link` | `{ok}` | |
| `PasswordRequest` | `POST /api/account/password` | `{currentPassword?, newPassword}` | `currentPassword` required when a hash exists; `newPassword` must reach the configured minimum (floor 8) |

`AuthUser`, `MeUser`, `AuthPolicy`, `MeResponse` are serialize-only;
`Credentials` and `DisplayNameBody` are both directions.

## Admin (`http/admin.rs`)

| Type | Endpoint | Wire shape | Notes |
| --- | --- | --- | --- |
| `AdminRoomRow` | `GET /api/admin/rooms` | `{id, slug, ownerId, ownerKind, participantCount, createdAt, updatedAt}` | `ownerKind` is lowercase `user`/`anonymous`; times are RFC 3339 instants; rows sorted by slug |
| `AdminRoomsResponse` | same | `{rooms, total}` | `total` across all pages |
| `AdminUserRow` | `GET /api/admin/users`, `PATCH /api/admin/users/{uid}` response | `{id, username, siteRole, disabled, loginMethods, createdAt}` | `createdAt` is an RFC 3339 instant |
| `ListQuery` | `GET /api/admin/users` (query) | `{limit, offset}` | `limit` default 50 (`ADMIN_LIST_DEFAULT_LIMIT`), max 200 (`ADMIN_LIST_MAX_LIMIT`), clamped by the route; `offset` default 0 |
| `PatchUser` | `PATCH /api/admin/users/{uid}` | `{siteRole?, disabled?}` | `{}` is a no-op returning the current row; `siteRole` other than `user`/`admin` → `400 invalid_site_role`; `disabled: true` revokes every session |

## Media (`http/media.rs`)

| Type | Endpoint | Wire shape | Notes |
| --- | --- | --- | --- |
| `CheckSuccess` | `POST /api/media/check` | `{playable, url, title, playbackMode, durationSeconds, isLive, native, streamCount, message}` | `playbackMode` is `direct`/`relay`; `durationSeconds` nullable; `message` is a `&'static str` |
| `CheckFailure` | `POST /api/media/check` | `{playable, url, title, failureReason, message}` | |
| `MediaCheckBody` | `POST /api/media/check` | `{url?}` | URL bounded by `MEDIA_CHECK_URL_MAX_BYTES = 2048` raw bytes |
| `LocalQuery` | `GET`/`HEAD /api/media/local/{id}` | `{vt?, uid?}` | Same |

## Rooms (`http/rooms.rs`)

Every mutating body nests `identity: AnonymousIdentity` (defaulted).

| Type | Endpoint | Wire shape | Notes |
| --- | --- | --- | --- |
| `ParticipantRoleRequest` | `PUT /api/rooms/{id}/participants/{userId}/role` | `{role, identity}` | Role `moderator` or `guest`; `owner` is rejected as `invalid_payload` |
| `ParticipantKickRequest` | `POST /api/rooms/{id}/participants/{userId}/kick` | `{identity}` | Body may be empty `{}` for a logged-in caller |
| `DeleteRequest` | `DELETE /api/rooms/{id}` | `{confirm, identity}` | `confirm` must equal the slug exactly |
| `CreateRoomRequest` | `POST /api/rooms` | `{roomId?, identity?}` | `roomId` is a custom slug (logged-in only); absent or blank takes a random slug |
| `CreateRoomResponse` | `POST /api/rooms` (201) | `{roomId}` | The claimed slug; the client joins it over the socket |
| `CurrentItem` | inside `MyRoomRow` | `{name, thumbnailUrl}` | `name` falls back to the source URL; `thumbnailUrl` null when no server thumbnail |
| `MyRoomRow` | `GET /api/me/rooms` | `{roomId, displayName?, createdAt, hasPassword, permanent, defaultJoinRole, currentItem, viewerCount}` | `createdAt` is the owner stamp as an RFC 3339 instant; `displayName` omitted when unset; `permanent` is the effective value (`is_permanent`); `currentItem` null when nothing queued; `viewerCount` is the live participant count |
| `MyRoomsResponse` | `GET /api/me/rooms` | `{rooms}` | Newest first, at most `MY_ROOMS_MAX = 200` |
| `AddUrlRequest` | `POST /api/rooms/{id}/playlist/items` | `{url, name?, identity}` | URL is SSRF-gated; room playlist limit enforced; `name` defaults to the URL |
| `AddLocalRequest` | `POST /api/rooms/{id}/playlist/items/local` | `{localMediaId, name, mimeType, sizeBytes, durationSeconds?, identity}` | Local file announced with `local-media:ready`; size `1..=MAX_SIZE_BYTES` (handler) |
| `MoveRequest` | `POST /api/rooms/{id}/playlist/items/{itemId}/move` | `{toIndex, identity}` | Item id is the source; only the destination index travels |
| `ImportRequest` | `POST /api/rooms/{id}/playlist/import` | `{previewId, entryIds, identity}` | Preview id from an earlier `playlist:preview`; entry ids in request order |
| `PlaylistAuthBody` | `DELETE .../playlist/items/{itemId}`, `POST .../playlist/items/{itemId}/retry` | `{identity}` | No other fields |
| `PlaylistStateResponse` | success body for playlist mutations | `{roomId, state}` | `state` is the shared `RoomStateView` (playlist, position, revision) |
| `ImportResponse` | `POST .../playlist/import` | `{outcome}` | `outcome` is the shared `ImportOutcome` |
| `RoomSettingsPatch` | `PATCH /api/rooms/{id}/settings` | `{joinPassword?, defaultRole?, youtubeIframe?, displayName?, slug?, sponsorBlock?, identity}` | See tri-state rules below |

### `RoomSettingsPatch` tri-state rules

`opt_opt` maps absent → `None`, explicit `null` → `Some(None)` (clear), any
other value → `Some(Some(_))`; a wrongly typed present value is a decode error
and the handler answers `invalid_payload`.

| Field | JSON | Rule |
| --- | --- | --- |
| `join_password` | `joinPassword` | String sets (empty rejected), `null` clears |
| `default_role` | `defaultRole` | `moderator` or `guest`; explicit `null` is rejected (`invalid_payload`) — there is no "clear" |
| `youtube_iframe` | `youtubeIframe` | Bool pins the room, `null` clears to the server default |
| `display_name` | `displayName` | String sets (blank clears to the slug), `null` clears |
| `slug` | `slug` | New custom slug; signed-in owner only |
| `sponsor_block` | `sponsorBlock` | `SponsorBlockPatch` (owner only) |
| `identity` | `identity` | Anonymous owner identity |

## System (`http/system.rs`)

### `ProblemBody`

Every error response (`Content-Type: application/problem+json`).

| Field | JSON | Notes |
| --- | --- | --- |
| `ty` | `type` | `bakawatch:problem:<code>` URN |
| `title` | `title` | Status reason phrase |
| `status` | `status` | Numeric status |
| `detail` | `detail` | Handler message, omitted when absent |
| `error` | `error` | Stable code, same as the URN suffix |
| `rooms` | `rooms` | Owned room ids; present only on the owned-rooms `400` of `DELETE /api/account` (sorted) |

`OwnedRoomsProblem` is an alias for `ProblemBody`. The module documents that
oas-forge's fixed `ProblemDetails` schema lacks `error` and `rooms`, so routes
emit `$ProblemBody` with `application/problem+json` instead.

### Rate-limit counters

| Type | JSON | Notes |
| --- | --- | --- |
| `LimitRejections` | `{rejected}` | 429s counted for one limit |
| `RateLimitLimits` | `{proxy_ip, proxy_token, media_check, playlist_preview}` | **No `rename_all`**, so these keys are snake_case on the wire, unlike the rest of this module. All four names are always present |
| `RateLimitSnapshot` | `{limits}` | |

Each limit maps to: proxy per-IP `GET/HEAD /api/media/proxy/{token}`; proxy
per-token, same route; `POST /api/media/check`; playlist preview (no route
wires it yet, per the doc comment).

### Health and readiness

| Type | Endpoint | Wire shape | Notes |
| --- | --- | --- | --- |
| `YtDlpMetrics` | inside health | `{videoFetched, videoFetchFailed, formatsSelected, postprocessStarted, postprocessCompleted, postprocessFailed}` (camelCase) | Hook counters since process start; lives here (not in media) so the health body can reference it |
| `HealthYtDlp` | inside health | `{metrics, statistics}` | `statistics` is the yt-dlp crate's own `GlobalSnapshot` serde JSON (a free-form object, keys and shape owned by the crate), `null` when no yt-dlp handle is attached |
| `HealthResponse` | `GET /api/health` | `{ok, valkey, draining, ytDlp, rateLimit}` | `ok` true when the process is up and Valkey answers `PING`; `valkey` is `"up"`/`"down"`; the route also returns 503 with the same body when Valkey is down |
| `ReadyResponse` | `GET /api/ready` | `{ok, ready, draining, valkey}` | `ready` equals `ok` |

Because `RateLimitLimits` has no camelCase rename, the full health JSON reads
`{"ok":…,"valkey":…,"draining":…,"ytDlp":{"metrics":{…},"statistics":…},
"rateLimit":{"limits":{"proxy_ip":{"rejected":n},…}}}`.
