# Room settings, moderation and account composables

Source files in `web/src/composables/`:

- `useRoomSecurity.ts` — owner room settings: join password, default join role,
  YouTube-IFrame override, display name, slug, SponsorBlock settings.
- `useParticipantModeration.ts` — role changes and kicks.
- `useRoomDelete.ts` — delete dialog flow.
- `useSession.ts` — thin wrapper over the session store.
- `usePasswordMinLength.ts` — server password minimum from `GET /api/auth/policy`.
- `useHashIdentity.ts` — read the anonymous identity from the URL hash and strip it.
- `controlUrl.ts` — `/control` URL with or without the identity hash.

## `useRoomSecurity.ts`

Settings go through `PATCH /api/rooms/{id}/settings`. The answer is merged into
local state exactly like the snapshot fan-out that follows it.

Exports: `DefaultJoinRole = 'guest' | 'moderator'`,
`YoutubeIframeOverride = boolean | null`, `RoomSecurity`
(`{joinPasswordEnabled, joinPasswordUpdatedAt: string | null, admissionVersion,
defaultJoinRole}`), `defaultRoomSecurity` (`false`, `null`, `0`, `'guest'`),
`extractRoomSecurity(message)`, `SponsorBlockPatchInput` (`{enabled?,
categories?}`), `RoomSecurityOptions` (`{getRoomId, getAnonymousPair?,
onRoomRenamed?}`), and `useRoomSecurity(socket, options | getRoomId)`.

### `extractRoomSecurity(message)`

`unwrapPayload`, then the source object is `frame.roomSecurity` if present,
else `frame.security`, else the frame itself. Copies only well-typed fields:
boolean `joinPasswordEnabled`; string-or-null `joinPasswordUpdatedAt`; finite
numeric `admissionVersion` (floored); `defaultJoinRole` when it is `'guest'` or
`'moderator'`. Unknown shapes return `{}`, so a merge never resets state.

The module also exports `RoomSecurityController =
ReturnType<typeof useRoomSecurity>`.

### Returned refs and actions

| Member | Type | Behaviour |
| --- | --- | --- |
| `security` | `Ref<RoomSecurity>` | Merged from snapshots and admission frames. |
| `settingsError` | `Ref<string>` | Inline error (empty when none). |
| `settingsPending` | `Ref<boolean>` | A PATCH is in flight. |
| `youtubeIframe` | `Ref<boolean>` | Effective flag. |
| `youtubeIframeOverride` | `Ref<YoutubeIframeOverride>` | Raw per-room override. |
| `displayName` | `Ref<string \| null>` | Room name; never leaves the tab. |
| `slug` | `Ref<string \| null>` | Current room slug from the snapshot; the settings form pre-fills it. |
| `sponsorBlock` | `Ref<SponsorBlockSettings>` | From the snapshot; defaults until one arrives. |
| `setPassword(password)` | `Promise<boolean>` | Rejects `''`; `sendPatch({joinPassword: password})`. |
| `clearPassword()` | `Promise<boolean>` | `sendPatch({joinPassword: null})`. |
| `setDefaultRole(role)` | `Promise<boolean>` | Rejects when unchanged; `sendPatch({defaultRole: role})`. |
| `setYoutubeIframe(enabled)` | `Promise<boolean>` | Rejects when unchanged; `sendPatch({youtubeIframe: enabled})`. |
| `setDisplayName(name)` | `Promise<boolean>` | Trims; rejects when unchanged; blank sends `null` (clears back to the slug). |
| `setSponsorBlock(patch)` | `Promise<boolean>` | `sendPatch({sponsorBlock: patch})`; owner only by server rule. |
| `setSlug(next)` | `Promise<boolean>` | Trims; rejects blank or unchanged; `sendPatch({slug})`. A successful rename that changes the room id calls `onRoomRenamed`. |
| `dispose()` | `void` | Unsubscribes the three socket handlers (also on unmount). |

### `sendPatch(fields)` (internal, async)

1. Returns `false` when a PATCH is already pending or `getRoomId()` is `''`.
2. `markPending()` (`settingsError = ''`, `settingsPending = true`).
3. `PATCH /api/rooms/{id}/settings` with `getAnonymousPair?.() ?? null`.
4. On error: `settingsPending = false`, `settingsError = ApiError.message` or
   `'Could not reach the server.'`, `false`.
5. On success: `mergePatchResponse(response)`, clear pending and error; when a
   `slug` was sent and `response.roomId` differs, call `onRoomRenamed`.

`fields` accepts `joinPassword?: string | null`, `defaultRole?:
DefaultJoinRole | null`, `youtubeIframe?: YoutubeIframeOverride`, `displayName?:
string | null`, `slug?: string`, `sponsorBlock?: SponsorBlockPatchInput`.

### Internal helpers and subscriptions

| Name | Purpose |
| --- | --- |
| `mergeSecurity(message)` | `extractRoomSecurity` merge; adopts `frame.roomId` as `slug`; `parseSponsorSettings(frame.sponsorBlock)` when present; `youtubeIframe` when boolean; `youtubeIframeOverride` when `null`/boolean; `displayName` when a string (blank → `null`) or explicit `null`. |
| `onAdmissionChanged(message)` | `mergeSecurity`, then `settingsPending = false` and `settingsError = ''` — the owner op landed. |
| `onRoomError(message)` | Only while `settingsPending`: `settingsError = parseRoomErrorText(message) ?? 'room-error'`, pending cleared. |
| `mergePatchResponse(response)` | Wraps the PATCH answer as `{type: 'room:snapshot', roomId, payload: response}` and merges it; idempotent with the socket update that follows. |
| Subscriptions | `room:snapshot` → `mergeSecurity`; `room:admission:changed` → `onAdmissionChanged`; `room:error` → `onRoomError`. |

## `useParticipantModeration.ts`

```ts
useParticipantModeration(getRoomId, getAnonymousPair) → { setRole, kick }
```

| Member | Behaviour |
| --- | --- |
| `setRole(userId, role)` | `run('Role not changed', () => updateParticipantRole(roomId, userId, role, pair))`. |
| `kick(userId)` | `run('Viewer not removed', () => kickParticipant(roomId, userId, pair))`. |
| `run(title, action)` (internal) | Awaits; on a throw shows `toasts.error(title, err.message or "<title>.")`. Success needs no local update: the snapshot and presence fan-out bring the change to every viewer. |

Side effects: `PUT /api/rooms/{id}/participants/{userId}/role` or `POST
/api/rooms/{id}/participants/{userId}/kick`, plus an error toast.

## `useRoomDelete.ts`

```ts
useRoomDelete(getRoom, router) → { confirmDelete, deleteBusy, deleteError,
                                   openDeleteDialog, onConfirmDelete }
```

| Member | Behaviour |
| --- | --- |
| `confirmDelete` | Dialog visibility; also cleared by `useRoomConnection` on `room:deleted`. |
| `deleteBusy` / `deleteError` | Progress and inline error. |
| `openDeleteDialog()` | Clears the error and opens the dialog. |
| `onConfirmDelete(typed)` | Returns without a room. `useDeleteRoomMutation().mutateAsync({id: room.id, confirm: typed})` (`DELETE /api/rooms/{id}`, which also invalidates the owned/admin room caches). Success → close the dialog and `router.push('/')`. Errors map to inline text: `confirm-mismatch`, `not-allowed`, `not-found` ("It may already have been deleted."), else the error message or `'Delete failed.'`. `deleteBusy` is reset in `finally`. |

## `useSession.ts`

Thin wrapper so callers do not import Pinia directly:

```ts
useSession() → { session, known, fetchMe, applyMe, ensureKnown }
```

`session`/`known` are `storeToRefs` of the session store; the three functions are
the store actions (`fetchMe` makes `GET /api/me`, `ensureKnown` memoises the
first load). Re-exports the `Session` type. No other side effects.

## `usePasswordMinLength.ts`

Returns `ComputedRef<number>`: `GET /api/auth/policy` data when loaded, else
`PASSWORD_MIN_LENGTH_FLOOR` (8, from `web/src/constants.ts`). The query is
`useAuthPolicyQuery` (key `['auth','policy']`). The floor never rejects a
password the server accepts; the server stays authoritative on submit. No
writes.

## `useHashIdentity.ts`

| Symbol | Purpose |
| --- | --- |
| `HashIdentity` | `{uid: string \| null; secret: string \| null}`. |
| `readHashIdentity()` | Parses `window.location.hash` as `URLSearchParams`, returns `uid`/`secret` when non-empty, and immediately replaces the history entry with `pathname + search` (`history.replaceState`), so the secret is gone from the address bar, a reload, a share or a pasted URL. The pair is only ever sent inside the `room:join` body. |

Internal `nonEmpty(value)` returns the string only when non-empty.

This is the consumer side of `controlUrlFor`; the two must agree on the `uid` and
`secret` parameter names.

## `controlUrl.ts`

```ts
controlUrlFor(roomId: string, loggedIn: boolean): string
```

- Base: `${window.location.origin}/room/${roomId}/control`.
- Logged-in: returns the base (the session cookie identifies the user there).
- Anonymous: `ensureAnonymousIdentity()` (creates the pair on first use, so this
  writes localStorage) and appends `#uid=<uid>&secret=<secret>` via
  `URLSearchParams`.

The hash is never sent to the server.
