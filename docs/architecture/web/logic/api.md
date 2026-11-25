# REST client layer

Source tree `web/src/api/` (the generated folder `api/generated/` is used, not
documented line by line):

| File | Role |
| --- | --- |
| `index.ts` | The active `api` object (single swap point) and type re-exports |
| `types.ts` | Shared contracts and `ApiError` |
| `queries.ts` | Pinia Colada query keys and GET query definitions |
| `mutations.ts` | Pinia Colada mutation definitions and cache invalidation |
| `http/index.ts` | Barrel over the area modules |
| `http/shared.ts` | Base URL config and the network error |
| `http/problem.ts` | RFC 9457 problem details |
| `http/account.ts` | `GET /api/me`, `POST /api/account/password`, `POST /api/account/display-name`, `DELETE /api/account` |
| `http/auth.ts` | `POST /api/auth/{register,login,logout}`, `GET /api/auth/policy`, OIDC login/link/unlink |
| `http/media.ts` | `POST /api/media/check` |
| `http/playlist.ts` | playlist mutations (add url/local, rename, remove, retry, move, import) |
| `http/rooms.ts` | `GET /api/me/rooms`, `DELETE /api/rooms/{id}`, participant role/kick, room settings patch |
| `http/admin.ts` | `GET /api/admin/users`, `PATCH /api/admin/users/{uid}`, `GET /api/admin/rooms` |

## Layering

```mermaid
flowchart TB
    UI["components / pages / composables / stores"] --> apiIdx["api/index.ts (api object)"]
    UI --> queries["api/queries.ts"]
    UI --> mutations["api/mutations.ts"]
    apiIdx --> http["api/http/*"]
    queries --> http
    mutations --> http
    http --> sdk["api/generated/sdk.gen.ts"]
    sdk --> genClient["api/generated/client.gen.ts (client)"]
    genClient --> net["same-origin fetch / navigations"]
    http --> problem["api/http/problem.ts"]
    http --> shared["api/http/shared.ts"]
    http --> events["telemetry/events.ts"]
```

Every SDK call returns `{data?, error?, response?, request?}`; the wrappers treat
`error === undefined && data !== undefined` as success. `response === undefined`
means the request never produced a response (network failure) and is reported as
`networkError()`. All error paths call `logApiFailure(method, routeTemplate,
status, durationMs)` (0 for network failures); auth and password flows also call
`logAuthOutcome`.

## `api/index.ts`

`api` groups functions by area; comments say which routes are real. Room
**creation** has no HTTP route: it is a `room:join` with no `roomId`.

| Group | Functions |
| --- | --- |
| `api.admin` | `listUsers`, `updateUser`, `listAllRooms`, `deleteRoom` |
| `api.auth` | `register`, `login`, `logout`, `changePassword`, `startOidcLogin`, `startOidcLink`, `unlinkOidc` |
| `api.account` | `setDisplayName`, `deleteAccount` |
| `api.me` | `getMe` |
| `api.playlist` | `checkMedia` |
| `api.rooms` | `deleteRoom`, `listMyRooms` |

Re-exported types: `AdminApiUser`, `AdminRoomRow`, `AuthApiUser`,
`AuthCredentials`, `DeleteAccountInput`, `MeApiResponse`, `MeApiUser`,
`MediaCheckApiResponse`, `MediaCheckRequest`, `MyRoomRow`,
`PasswordChangeRequest` (from `./http`); `AdminUser`, `ApiErrorType` (alias of
`ApiError`), `MediaCheckResult`, `MeResponse`, `RoomDetail` (from `./types`).
`ApiError` is re-exported as a value.

## `api/types.ts`

| Symbol | Definition |
| --- | --- |
| `SiteRole` | `'user' \| 'admin'`. |
| `PlaybackMode` | `'direct' \| 'relay'`. |
| `ApiError` (class, extends `Error`) | `constructor(code: string, message: string)`; `code` is a stable string the UI branches on. `name` is not overridden. |
| `MediaCheckResult` | `{playable, url, title, playbackMode, reason?, message?}`. |
| `PlaylistPreviewEntry` | `{entryId, index, title, durationSeconds?, isLive, duplicate, unavailable?, thumbnailUrl?}` (legacy shape; the socket preview parser in `playlistMessages.ts` is the one used for imports). |
| `PlaylistPreview` | `{previewId, entries, truncated, totalCount}`. |
| `RoomSummary` | `{id, slug, isOwner, itemCount}`. |
| `PlaylistItem` | `{id, name, durationSeconds?, isLive}`. |
| `RoomDetail` | `RoomSummary & {items: PlaylistItem[]}`. Used by `useRoomConnection.room`. |
| `AdminUser` | `{uid, username, role: SiteRole, disabled, loginMethods}`. |
| `MeResponse` | `{userId, username, displayName, role, loginMethods, hasPassword, canCreateRooms, canChooseSlug}`. |

## `api/queries.ts`

`queryKeys` is the single source of truth; mutations invalidate through it and
the session/my-rooms stores seed it with `setQueryData`.

| Key | Value | Note |
| --- | --- | --- |
| `me` | `['me']` | Prefix-matches `myRooms`, so one invalidation refreshes both. |
| `myRooms` | `['me', 'rooms']` | |
| `adminUsers` | `['admin', 'users']` | |
| `adminRooms` | `['admin', 'rooms']` | |
| `authPolicy` | `['auth', 'policy']` | |

| Query | Key | Query function |
| --- | --- | --- |
| `useMeQuery` | `me` | `getMe()` |
| `useAuthPolicyQuery` | `authPolicy` | `getPasswordPolicy()` |
| `useMyRoomsQuery` | `myRooms` | `listMyRooms()` |
| `useAdminUsersQuery` | `adminUsers` | `listUsers()` |
| `useAdminRoomsQuery` | `adminRooms` | `listAllRooms()` |

The comment on `useMeQuery` notes it is consumed indirectly: the session store
fetches through the wrapper and seeds the cache entry, so guards and pages keep
calling `useSession()`.

## `api/mutations.ts`

`invalidateSession()` (internal) calls
`useQueryCache().invalidateQueries({key: ['me']})`, which covers `['me']` and
`['me','rooms']`.

| Mutation | Variables | HTTP | Invalidation |
| --- | --- | --- | --- |
| `useLoginMutation` | `AuthCredentials` | `POST /api/auth/login` | `['me']` |
| `useRegisterMutation` | `AuthCredentials` | `POST /api/auth/register` | `['me']` |
| `useLogoutMutation` | — | `POST /api/auth/logout` | `['me']` |
| `useChangePasswordMutation` | `PasswordChangeRequest` | `POST /api/account/password` | `['me']` (other sessions are revoked, this one survives) |
| `useSetDisplayNameMutation` | `string \| null` | `POST /api/account/display-name` | `['me']` |
| `useDeleteAccountMutation` | `{currentPassword?, typedUsername?}` | `DELETE /api/account` | `['me']` |
| `useUnlinkOidcMutation` | `provider: string` | `DELETE /api/auth/oidc/link` | `['me']` |
| `useDeleteRoomMutation` | `{id, confirm}` | `DELETE /api/rooms/{id}` | `['me','rooms']` and `['admin','rooms']` |
| `useUpdateUserMutation` | `{uid, patch}` | `PATCH /api/admin/users/{uid}` | `['admin','users']` |
| `useCheckMediaMutation` | `MediaCheckRequest` | `POST /api/media/check` | none (one-shot) |

## `http/shared.ts`

| Symbol | Purpose |
| --- | --- |
| `API_BASE` | `import.meta.env.VITE_API_BASE ?? ''` — same-origin by default. Module side effect: `client.setConfig({baseUrl: API_BASE, credentials: 'same-origin'})`, so importing `api/http` configures the generated client for the whole app. |
| `networkError()` | `new ApiError('network-error', 'Could not reach the server.')`. |

## `http/problem.ts`

RFC 9457 problem details from the backend. The web branches on the whole `type`
value, not on `title`/`status`.

| Symbol | Purpose |
| --- | --- |
| `PROBLEM_TYPE_PREFIX` | `'bakawatch:problem:'`. |
| `PROBLEM_TYPE` | Map of the branchable full `type` values (see below). |
| `ProblemError` (class) | `type`, `code` (type without the prefix, URI-decoded; for logs/display only), `status`, `title`, `detail`, and `message = detail ?? title`; `name = 'ProblemError'`. |
| `problemFrom(response, body)` | Builds a `ProblemError`. Status from `response?.status ?? 0`; when the body is not an object or `type` lacks the prefix, returns `type: ''`, `code: ''`, empty title, no detail (the caller then uses a fallback). `status` prefers the numeric body field. |
| `problemText(problem, fallback)` | `fallback` when `type === ''`; else `detail` when present; else `"<title or 'Request failed'> (<status>)"`. |

`PROBLEM_TYPE` entries: `accountDisabled`, `confirmMismatch`,
`currentPasswordRequired`, `forbidden`, `invalidCurrentPassword`,
`invalidDisplayName`, `invalidPayload`, `invalidSiteRole`, `invalidUsername`,
`lastLoginMethod`, `ownedRooms`, `passwordTooShort`, `roomNotFound`,
`playlistLimit`, `playlistPreviewRequired`, `selfActionForbidden`, `slugInvalid`,
`ssrfBlocked`, `slugTaken`, `targetNotInRoom`, `cannotChangeOwner`,
`unauthorized`, `unknownProvider`, `usernameTaken`.

Internal: `decodeCode(encoded)` (`decodeURIComponent`, returns the input on a
throw).

## `http/account.ts`

| Symbol | HTTP | Inputs → Output | Error mapping (stable `ApiError.code`) |
| --- | --- | --- | --- |
| `PasswordChangeRequest` | — | `{currentPassword?, newPassword}` | — |
| `MeApiUser` | — | `{id, username, displayName?, siteRole}` | — |
| `MeApiResponse` | — | `{user: MeApiUser \| null, loginMethods, canCreateRooms, canChooseSlug}` | — |
| `changePassword(input)` | `POST /api/account/password` | `Promise<void>`; `currentPassword` omitted when undefined | network → `network-error`; 401 `not-authenticated`; 400 `current-password-required`; 400 `password-too-short`; other 400 `password-failed`; 403 `invalid_current_password` → `wrong-password`; other 403 `local-auth-disabled`; else `password-failed`. Telemetry: success logs `logAuthOutcome('password-change','success',204)`; failures log `logApiFailure` + `logAuthOutcome(...,'error',status)`. |
| `getMe()` | `GET /api/me` | `Promise<MeResponse>`; anonymous answer maps to all-null fields, `hasPassword: false`; otherwise `role` = `'admin'` when `siteRole === 'admin'`, `hasPassword = loginMethods.includes('local')` | network → `network-error`; else `me-failed` with the problem text or `Session lookup failed (HTTP n).` |
| `setDisplayName(displayName)` | `POST /api/account/display-name` | `Promise<string \| null>` (the server's trimmed value) | 401 `not-authenticated`; 400 `invalid_display_name` → `invalid-display-name`; else `display-name-failed`. |
| `DeleteAccountInput` | — | `{currentPassword?, typedUsername?}` | — |
| `deleteAccount(input)` | `DELETE /api/account` | `Promise<string[]>`; `[]` on success (the owned-room ids on refusal) | 401 `not-authenticated`; 400 `owned_rooms` → `owned-rooms` with `err.rooms` (string array from the problem's `rooms` member); 400 `current-password-required`; 403 `invalid_current_password` → `wrong-password`; other 403 `confirmation-mismatch`; else `delete-failed`. |

## `http/auth.ts`

| Symbol | Behaviour |
| --- | --- |
| `AuthCredentials` | `{username, password}`. |
| `AuthApiUser` | `{uid, username, siteRole}`. |
| `startOidcLogin()` | Logs `logAuthOutcome('oidc-login','started')` and navigates with `window.location.assign` to `<API_BASE>/api/auth/oidc/login`. A navigation, not a fetch: the endpoint answers 302 to the IdP. |
| `startOidcLink()` | Same for `/api/auth/oidc/link` (`'oidc-link'`). Requires a session. |
| `unlinkOidc(provider = 'oidc')` | `DELETE /api/auth/oidc/link` with `{provider}` in body **and** query. Errors: 401 `not-authenticated`; 400 `last_login_method` → `last-login-method`; other 400 `unlink-failed`; 404 `unknown_provider` → `unknown-provider`; other 404 `not-linked`; else `unlink-failed`. |
| `register(input)` | `POST /api/auth/register` → `AuthApiUser` (validated by `isAuthUser`, else `register-failed`). Errors: 409 `username_taken` → `username-taken`; 400 `password_too_short` → `password-too-short`; 400 `invalid_username` → `invalid-username`; other 400 `register-failed`; 403 `local-auth-disabled`; else `register-failed`. Telemetry: `logAuthOutcome('register', …)`. |
| `login(input)` | `POST /api/auth/login` → `AuthApiUser`. Errors: 401 `invalid-credentials` (unknown user and wrong password share one body); 403 `account_disabled` → `account-disabled`; other 403 `local-auth-disabled`; 429 → `too-many-attempts`, appending `, try again in <Retry-After>s` from the header; else `login-failed`. Telemetry: `logAuthOutcome('login', …)`. |
| `getPasswordPolicy()` | `GET /api/auth/policy` → `passwordMinLength: number`; any failure → `ApiError('policy-failed', 'Could not load the password rules.')`. No telemetry. |
| `logout()` | `POST /api/auth/logout` → `void`. 403 `local-auth-disabled`; else `logout-failed`. Telemetry: `logAuthOutcome('logout', …)`. |
| `isAuthUser(body)` | Type guard: object with `uid`, `username`, `siteRole` keys. |

## `http/media.ts`

| Symbol | Behaviour |
| --- | --- |
| `MediaCheckRequest` | `{url}`. |
| `MediaCheckSuccess` | `{playable: true, url, title, playbackMode, durationSeconds, isLive, native, streamCount, message}`. |
| `MediaCheckFailure` | `{playable: false, url, title, failureReason, message}`. |
| `MediaCheckApiResponse` | Union of the two (resolver failures answer 200 with `playable: false`, so the verdict is narrowed at runtime). |
| `checkMedia(input)` | `POST /api/media/check` → `MediaCheckResult`. 400 (not a URL at all) maps to `{playable: false, reason: 'invalid-url', title: url, playbackMode: 'direct', message: problem text or 'Paste a valid http(s) URL.'}` **without** throwing and without a failure log. Network → `network-error`; other failures → `ApiError('check-failed', …)`; both of those log `logApiFailure`. |

Internal `toResult(data)` maps success/failure to the shared shape (failure uses
`playbackMode: 'direct'` and `reason: failureReason`).

## `http/playlist.ts`

All calls attach the stored anonymous pair when one exists (same pair as
`room:join`), inside an `identity: {userId, userSecret}` object; logged-in callers
omit it. The server fans out `room:snapshot` after each mutation, so callers do
not apply the answers locally.

| Function | HTTP | Returns |
| --- | --- | --- |
| `addPlaylistUrl(roomId, url)` | `POST /api/rooms/{id}/playlist/items {url, identity?}` | `PlaylistItemDto` |
| `addPlaylistLocal(roomId, local)` | `POST /api/rooms/{id}/playlist/items/local {localMediaId, name, mimeType, sizeBytes, durationSeconds?, identity?}` | `PlaylistItemDto` |
| `renamePlaylistItem(roomId, itemId, name)` | `PATCH /api/rooms/{id}/playlist/items/{itemId} {name, identity?}` | `PlaylistStateResponse` |
| `removePlaylistItem(roomId, itemId)` | `DELETE …/items/{itemId}` with `{identity?}` body | `PlaylistStateResponse` |
| `retryPlaylistItem(roomId, itemId)` | `POST …/items/{itemId}/retry {identity?}` | `PlaylistStateResponse` |
| `movePlaylistItem(roomId, itemId, toIndex)` | `POST …/items/{itemId}/move {toIndex, identity?}` | `PlaylistStateResponse` |
| `importPlaylist(roomId, previewId, entryIds)` | `POST /api/rooms/{id}/playlist/import {previewId, entryIds, identity?}` | `ImportResponse` (`outcome.added/skipped/failed`) |

Error mapping in `throwPlaylistError(method, path, startedAt, result, action,
url)`: network → `network-error`; 403 `not-allowed`; 404 `not-found` (message
`'The playlist item was not found.'` for `item_not_found`/`preview_not_found`,
else `'Room not found.'`); 409 `playlist_limit` → `playlist-full`; 400
`ssrf_blocked` → `ssrf-blocked` with a sentence naming the typed host
(`ssrfText`); 409 `playlist_preview_required` → `playlist-preview-required`
(a series/season link imports as a preview); else `playlist-failed` with
`"<action> (HTTP n)."`.

Internals: `identityFields()`; `hostOf(url)` (hostname or the raw text);
`ssrfText(detail, url)` (`blocked IP address…` → "This address (host) is on a
private network…"; `blocked hostname…` → "This host (host) is not allowed…"; else
the detail); `unwrap(method, path, startedAt, result, action, url = '')` returns
`data` or throws.

## `http/rooms.ts`

Re-exports `ParticipantKickRequest`, `ParticipantRoleRequest`,
`RoomSettingsPatch`, `RoomSnapshotPayload` from the generated types.

| Symbol | Behaviour |
| --- | --- |
| `MyRoomCurrentItem` | `{name, thumbnailUrl?}` (name falls back to the source URL server-side). |
| `MyRoomRow` | `{roomId, displayName?, createdAt, hasPassword, defaultJoinRole, permanent, currentItem: MyRoomCurrentItem \| null, viewerCount}`. |
| `listMyRooms()` | Plain `fetch` to `<API_BASE>/api/me/rooms` with `credentials: 'same-origin'` (no generated operation exists). 401 → `not-logged-in`; other non-2xx → `rooms-failed`; a JSON parse error or a body without a `rooms` array → `rooms-failed`. Validates rows with `isMyRoomRow`, returns at most 200. Telemetry: `logApiFailure` on every failure path. |
| `deleteRoom(id, confirm)` | `DELETE /api/rooms/{id}` with `{confirm, identity?}` (pair when present). 400 `confirm_mismatch` → `confirm-mismatch`; 401 `not-logged-in`; 403 `not-allowed`; 404 `not-found`; else `delete-failed`. |
| `ParticipantRole` | `'moderator' \| 'guest'`. |
| `updateParticipantRole(id, targetUserId, role, anonymous?)` | `PUT /api/rooms/{id}/participants/{userId}/role {role, identity?}` → `RoomSnapshotPayload`. `cannot_change_owner` → `cannot-change-owner`; 404 `not-found`; 403 `not-allowed`; 400 `invalid-payload`; else `role-failed`. |
| `AnonymousRoomPair` | `{userId, userSecret}`. |
| `patchRoomSettings(id, patch, anonymous?)` | `PATCH /api/rooms/{id}/settings {…patch, identity?}` → `RoomSnapshotPayload` (the new `roomId` after a rename). `slug_taken` → `slug-taken`; `slug_invalid` → `slug-invalid`; 404 `not-found`; 403 `not-allowed`; 400 `invalid-payload`; else `settings-failed`. Tri-state fields clear on explicit `null` (`joinPassword`, `youtubeIframe`, `displayName`). |
| `kickParticipant(id, targetUserId, anonymous?)` | `POST /api/rooms/{id}/participants/{userId}/kick {identity?}` → `RoomSnapshotPayload`. `cannot_kick_self` (problem code) → `cannot-kick-self`; 404 `not-found`; 403 `not-allowed`; 400 `invalid-payload`; else `kick-failed`. |

Internals: `isMyRoomRow(row)` (type guard checking every required field and the
optional `displayName`), `isMyRoomCurrentItem(item)`.

## `http/admin.ts`

| Symbol | Behaviour |
| --- | --- |
| `AdminApiUser` | `{id, username, siteRole, disabled, loginMethods, createdAt}`. |
| `UpdateUserPatch` | `{siteRole?: 'user' \| 'admin'; disabled?: boolean}`. |
| `listUsers(limit = 50, offset = 0)` | `GET /api/admin/users?limit&offset` (max 200) → `AdminUser[]` via `toAdminUser`. Errors through `adminError`. |
| `updateUser(uid, patch)` | `PATCH /api/admin/users/{uid}` → `AdminUser`. 400 `self_action_forbidden` → `self-action-forbidden`; 400 `invalid_site_role` → `invalid-role`; else `adminError`. |
| `AdminRoomRow` | `{id, slug, ownerId, ownerKind, participantCount, createdAt}`. |
| `listAllRooms()` | Pages `GET /api/admin/rooms?limit=200&offset` until `total` is reached (or a page is empty), concatenating rows. The 200 body is untyped `{rooms, total}`; a shape mismatch is reported as `admin-failed` at status 200. |

Internal `toAdminUser(data)` maps `id → uid` and `siteRole === 'admin' →
'admin'`, else `'user'`. Internal `adminError(status, body, fallback)` maps 401 →
`not-logged-in`, 403 → `not-allowed`, 404 → `not-found`, else `admin-failed`
with the problem text.

## `http/index.ts`

Barrel that re-exports every name the original single-file client exported:

- types: `DeleteAccountInput`, `MeApiResponse`, `MeApiUser`,
  `PasswordChangeRequest`, `AdminApiUser`, `AdminRoomRow`, `UpdateUserPatch`,
  `AuthApiUser`, `AuthCredentials`, `MediaCheckApiResponse`,
  `MediaCheckFailure`, `MediaCheckRequest`, `MediaCheckSuccess`, `ProblemError`,
  `MyRoomRow`;
- values: `changePassword`, `deleteAccount`, `getMe`, `setDisplayName`,
  `listAllRooms`, `listUsers`, `updateUser`, `getPasswordPolicy`, `isAuthUser`,
  `login`, `logout`, `register`, `startOidcLink`, `startOidcLogin`, `unlinkOidc`,
  `checkMedia`, `addPlaylistLocal`, `addPlaylistUrl`, `importPlaylist`,
  `movePlaylistItem`, `removePlaylistItem`, `renamePlaylistItem`,
  `retryPlaylistItem`, `PROBLEM_TYPE`, `problemFrom`, `problemText`, `API_BASE`,
  `networkError`, `deleteRoom`, `listMyRooms`.

Not re-exported there but public in their modules: `updateParticipantRole`,
`patchRoomSettings`, `kickParticipant`, `AnonymousRoomPair`, `ParticipantRole`,
`AdminApiUser`-related helpers and the playlist DTO types (imported directly from
`./http/playlist` and `./http/rooms` by the composables).
