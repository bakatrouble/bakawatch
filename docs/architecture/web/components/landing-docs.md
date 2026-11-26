# Landing page, API reference pages, legal placeholders

Source: `web/src/pages/Landing.vue`, `web/src/components/playlist/MediaTester.vue`,
`web/src/components/docs/DocsBar.vue`, `web/src/pages/DocsScalarRest.vue`,
`web/src/pages/DocsScalarWs.vue`, `web/src/pages/DocsRedocRest.vue`,
`web/src/pages/DocsRedocWs.vue`, `web/src/pages/Imprint.vue`,
`web/src/pages/Privacy.vue`, `web/src/pages/Terms.vue`.

## `pages/Landing.vue`

Purpose: the `/` page — description, one start form (join or create), the
"how it works" steps, and the media compatibility tester.

Props/emits/exposes: none (route page).

Children: `MediaTester`, `Dices` / `Play` icons, `UInput`, `UButton`,
`router-link` is not used here.

Stores/composables: `useRouter`, `useSession()` → `session`, `fetchMe`.

State:

- `error = ref('')` — validation and refusal text under the start form.
- `pasteLink = ref('')` — the room link/id input.
- `customSlug = ref('')` — the custom-slug input.
- `mediaTab = ref<'url' | 'file'>('url')` — which tester panel shows.

Constants:

- `steps` — three `{title, text}` objects rendered by `v-for`.
- `slugSchema` — valibot: min 1 ("Slug is required."), max 128 ("At most 128
  characters."), regex `/^[a-z0-9\-_]+$/` ("Only a–z, 0–9, - and _.").

Functions:

- `extractRoomId(input): string` — trims the input, runs `/room\/([^/?#]+)/`
  and returns the captured id, otherwise the whole trimmed string. A pasted
  `https://host/room/abc?x` therefore yields `abc`.
- `anonymousPair()` — `null` for a logged-in session; otherwise the browser-kept
  pair from `ensureAnonymousIdentity()` as `{userId, userSecret}`.
- `createAndOpen(roomId | null)` — clears `error`; `api.rooms.createRoom(roomId,
  anonymousPair())` (`POST /api/rooms`, generated SDK); on success pushes
  `{name:'room', params:{id}}` with the returned id; a failure sets `error` to
  the `ApiError` message.
- `claimOrOpen(name)` — `createRoom(name, null)`; on success opens the returned
  id; `slug-taken` opens `name` (the existing room); other failures set `error`.
- `onRandomRoom(): Promise<void>` — clears `error`. If
  `!session.value.canCreateRooms`, sets "Room creation is disabled for guests
  right now. Log in first." and stops. Otherwise `createAndOpen(null)`.
- `onCustomSlug(): Promise<void>` — validates `customSlug.value.trim().toLowerCase()`
  against `slugSchema`; invalid input joins the issues into `error` and stops.
  Otherwise `claimOrOpen(slug)`.
- `onPasteLink(): Promise<void>` — `extractRoomId(pasteLink)`; empty sets "Paste
  a room link or id first."; a logged-in caller typing a plain name (not a link)
  gets `claimOrOpen(name.toLowerCase())`; anything else pushes the room route with
  that id (join only).
- `onMounted` → `void fetchMe()` so `session.canCreateRooms` / `canChooseSlug`
  are current before the buttons are used.

User actions:

| Element | Action |
| --- | --- |
| Start form submit / "Go" | `onPasteLink` → navigate to room |
| Dice button (`aria-label="random room"`) | `onRandomRoom` → `POST /api/rooms`, then the room route with the returned id |
| Custom-slug form submit / "Create" (shown only when logged in and `canChooseSlug`) | `onCustomSlug` → `POST /api/rooms` with the slug, then the room route (an existing slug opens that room) |
| "URL" / "Local file" tabs (`role="tab"`) | set `mediaTab`; "Local file" shows the hint "Local files are shared from inside a room after you join." |

Network: `GET /api/me` on mount; room creation is `POST /api/rooms`. The landing
page sends no WebSocket frames: the room page joins the created room.

Component tree:

```mermaid
flowchart TB
    landing["Landing"] --> hero["Hero + start form"]
    landing --> steps["How it works (ol)"]
    landing --> tester["Media compatibility section"]
    tester --> tabs["URL / Local file tabs"]
    tester --> mt["MediaTester (when tab = url)"]
    mt --> check["POST /api/media/check"]
```

## `components/playlist/MediaTester.vue`

Purpose: pre-flight check whether a URL can be played and synced.

Props: none. Emits: none. Exposes: nothing.

Children: `UInput`, `UButton`.

API: `useCheckMediaMutation()` → `POST /api/media/check` with `{url}`; the
mutation has no cache to invalidate.

State: `url`, `busy`, `error`, `result: MediaCheckResult | null`.

Functions:

- `onCheck(): Promise<void>` — sets `busy`, clears `error` and `result`, awaits
  the mutation and stores the answer. Failure stores the error message or
  "Check failed."; `busy` cleared in `finally`.

Template: a form (submit → `onCheck`) with the URL input and a Check button
("Checking…" while busy). Result rendering:

- `result.playable` → "Playable: {title} ({playbackMode})".
- otherwise → "Not playable ({reason})" in yellow.
- `result.message` (when present) in muted text.

The input is not validated client-side; an empty URL is sent as-is and the
server decides.

## `components/docs/DocsBar.vue`

Purpose: the minimal bar above every API reference page: a back link and four
tab links.

Props/emits/exposes: none.

Children: `router-link` only.

State:

- `tabs` — static list: `/docs/scalar/rest` "Scalar REST",
  `/docs/scalar/ws` "Scalar WebSocket", `/docs/redoc/rest` "Redoc REST",
  `/docs/redoc/ws` "Redoc WebSocket".
- `tab(path)` — returns the active classes (`bg-muted font-medium`) when
  `route.path === path`, else the muted hover classes.

`useRoute()` is used only for the active styling. Navigation is plain router
links; no API calls, no socket. The bar is why `App.vue` hides the shell chrome
on `/docs*`.

## Docs pages

All four render `DocsBar` above a reference viewer inside
`div.min-h-[70dvh]`, and fetch a YAML document served by the backend:

| Page | Loader | Document |
| --- | --- | --- |
| `DocsScalarRest.vue` | `<ApiReference :configuration="{url}">` from `@scalar/api-reference` (+ its CSS) | `/api/openapi.yaml` |
| `DocsScalarWs.vue` | same | `/api/asyncapi.yaml` |
| `DocsRedocRest.vue` | `init('/api/openapi.yaml', {disableTelemetry:true}, el)` from `redoc/bundles/redoc.standalone.js` | `/api/openapi.yaml` |
| `DocsRedocWs.vue` | same with the async document | `/api/asyncapi.yaml` |

The Scalar pages have no script functions beyond the `configuration` constant.

The Redoc pages:

- `el = ref<HTMLElement|null>(null)` — mount node.
- `root: {unmount: () => void} | null` — the Redoc instance.
- `onMounted` — when `el.value` exists, `root = init(url, {disableTelemetry: true}, el.value)`.
- `onUnmounted` — `root?.unmount()`, then `root = null`. The Redoc bundle is
  therefore torn down when the route changes.

Redoc's `init` returns `{unmount}` per its use here; the exact bundle typings are
not imported (the local type is structural).

## Legal placeholders

`Imprint.vue`, `Privacy.vue`, `Terms.vue` each contain an empty
`<script setup lang="ts">` block and a `<main><h1>Imprint|Privacy|Terms</h1></main>`.
No props, state, API calls or actions. They exist so the footer links resolve.
