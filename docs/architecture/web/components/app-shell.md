# App shell and bootstrap

Source: `web/src/main.ts`, `web/src/App.vue`, `web/src/router/index.ts`,
`web/src/stores/account-dialog.ts`, `web/src/stores/auth-modal.ts`,
`web/src/stores/my-rooms.ts`, `web/src/stores/settings-dialog.ts`.

## `main.ts` — bootstrap

```ts
import { PiniaColada } from '@pinia/colada';
import { createPinia } from 'pinia';
import { createApp } from 'vue';
import App from './App.vue';
import { router } from './router';
import './style.css';
import ui from '@nuxt/ui/vue-plugin';
import { isTelemetryEnabled } from './telemetry/gate';
```

Steps, in order:

1. **Telemetry (lines 10-15).** `isTelemetryEnabled()` reads the build/runtime
   gate. When true, `import('./telemetry/browser')` lazily fetches the
   OpenTelemetry chunk and then calls `initBrowserTelemetry()`. The import is
   not awaited, is never done before the first render, and events emitted
   before the chunk loads are dropped (the comment says this matches the
   pre-SDK behaviour).
2. `createApp(App)` creates the application instance from `App.vue`.
3. `createPinia()` creates the Pinia instance; `app.use(pinia)` registers it.
   `stores/*` are only usable after this.
4. `app.use(PiniaColada)` registers the Pinia Colada query/mutation cache with
   default options (5 s stale time, refetch on mount/focus/reconnect, per the
   code comment; no custom plugins).
5. `app.use(router)` registers the vue-router instance exported by
   `router/index.ts`. Route components are lazy `import()` functions, so each
   page is its own chunk.
6. `app.use(ui)` registers the Nuxt UI Vue plugin (components used by pages are
   additionally imported explicitly in each SFC).
7. `app.mount('#app')` mounts into the `#app` element of `web/index.html`.

Bootstrap sequence:

```mermaid
sequenceDiagram
    participant HTML as "index.html"
    participant Main as "main.ts"
    participant Gate as "telemetry/gate.ts"
    participant Otel as "telemetry/browser.ts (chunk)"
    participant Vue as "Vue app"
    HTML->>Main: load module
    Main->>Gate: isTelemetryEnabled()
    alt telemetry enabled
        Main-)Otel: dynamic import (not awaited)
        Otel-->>Main: initBrowserTelemetry()
    end
    Main->>Vue: createApp(App)
    Main->>Vue: use(pinia)
    Main->>Vue: use(PiniaColada)
    Main->>Vue: use(router)
    Main->>Vue: use(ui)
    Main->>Vue: mount('#app')
    Vue->>Vue: App.vue setup + router-view
```

Error handling: none in `main.ts`. A failure in `initBrowserTelemetry` is not
caught (the `.then` has no rejection handler); a failure in any `app.use` or in
`mount` propagates as an uncaught error.

## `App.vue` — application shell

Imports `UApp`, `computed`, `useRoute`, the favicon SVG, `AccountControls`,
`AuthModal`, `AccountDialog`, `MyRoomsDialog`, `SettingsDialog`, and the three
dialog stores plus the my-rooms store.

Script (one computed):

- `isBare = computed(() => route.name === 'room' || route.path.startsWith('/docs'))`
  — true on the room page and every `/docs*` path. The header and footer are
  hidden then because those pages render their own chrome (the room page its
  own header/footer, the docs pages their `DocsBar`).
- Store instances `accountDialog`, `myRooms`, `settingsDialog` are created (no
  calls in setup; visibility changes come from other components).

Template structure:

```
u-app (toaster bottom-center)
└─ div.app-root.app-shell
   ├─ header            v-if !isBare
   │  └─ div.app-header-inner
   │     ├─ router-link "/" (logo + "bakawatch")
   │     └─ nav[aria-label=account] > AccountControls
   ├─ div.flex-1 > router-view
   ├─ footer            v-if !isBare
   │  └─ div.app-footer-inner
   │     ├─ p "© 2026 bakawatch"
   │     └─ nav[aria-label=legal]
   │        ├─ router-link /imprint  "Imprint"
   │        ├─ router-link /privacy  "Privacy"
   │        ├─ router-link /terms    "Terms"
   │        └─ router-link /docs/scalar/rest "API docs"
   ├─ AuthModal
   ├─ AccountDialog     v-model:open = accountDialog.open
   ├─ MyRoomsDialog     v-model:open = myRooms.open
   └─ SettingsDialog    v-model:open = settingsDialog.open
```

Scoped styles: `.app-root` is a full-height flex column with
`bg-background text-foreground`; `.app-header-inner` is a 3 rem (h-12) bar
capped at `max-w-5xl`; `.app-footer-inner` is a wrapped row of muted small text.

Dialog pattern: each dialog receives `open` and emits `update:open`; because the
store ref is passed with `v-model:open`, a close inside the dialog writes
`store.open = false`. `AccountDialog` and `MyRoomsDialog` also emit
`update:open` directly. The dialogs are always mounted; `UModal` renders
nothing while closed.

Component tree of the shell:

```mermaid
flowchart TB
    app["App.vue"] --> uapp["UApp (toaster)"]
    app --> shell["div.app-root"]
    shell --> header["header (when !isBare)"]
    header --> acct["AccountControls"]
    shell --> rv["router-view"]
    shell --> footer["footer (when !isBare)"]
    shell --> auth["AuthModal"]
    shell --> accountDlg["AccountDialog"]
    shell --> roomsDlg["MyRoomsDialog"]
    shell --> settingsDlg["SettingsDialog"]
    auth --> loginForm["LoginForm"]
    auth --> registerForm["RegisterForm"]
    accountDlg --> passwordForm["PasswordForm"]
    roomsDlg --> loadingRows["LoadingRows"]
```

## Dialog visibility stores

All four are tiny `defineStore` setup stores; they hold no server data except
`my-rooms`.

### `stores/account-dialog.ts`

- State: `open = ref(false)`.
- `show()` sets `open = true`; `close()` sets `open = false`.
- Opening is triggered by the header "Profile" menu item and by the `/account`
  route's `beforeEnter` guard; closing does not change the route (routing is
  owned by whoever opened it).

### `stores/auth-modal.ts`

- State: `open = ref(false)`, `mode = ref<AuthMode>('login')`, where
  `AuthMode = 'login' | 'register'`.
- `openLogin()` sets `mode = 'login'`, `open = true`.
- `openRegister()` sets `mode = 'register'`, `open = true`.
- `close()` sets `open = false`.
- `setMode(next)` sets `mode` only (used by the switch link inside the modal).

### `stores/settings-dialog.ts`

- State: `open = ref(false)`; `show()` / `close()` set it.

### `stores/my-rooms.ts`

Wraps one Pinia Colada query and the dialog flag.

- `myRoomsQuery = useQuery({ key: [...queryKeys.myRooms], query: () => listMyRooms(), enabled: false })`
  — `enabled: false` means mounting the store or dialog never fetches.
- `rooms` = query data or `[]`; `loading` = `isLoading`; `error` = the query
  error's message or `null` (non-`Error` values become `'Could not load rooms.'`).
- `load()` returns early while already loading, otherwise awaits `refetch()`.
- `open = ref(false)`; `show()` sets `open = true` and calls `load()` (fire and
  forget).
- `reset()` seeds the cache entry with `[]` via `useQueryCache().setQueryData`
  (used after account changes so a previous account's rooms do not linger; no
  in-scope component calls it).

Network: `listMyRooms()` is `GET /api/me/rooms` (plain fetch wrapper; see
[../logic/api.md](../logic/api.md)).

## `router/index.ts` — routes and guards

`createRouter({ history: createWebHistory(), routes })`. Route table:

| Path | Name | Component (lazy) | Meta / behaviour |
| --- | --- | --- | --- |
| `/` | `landing` | `pages/Landing.vue` | — |
| `/room/:id` | `room` | `pages/Room.vue` | — |
| `/room/:id/embed` | `embed` | `pages/Embed.vue` | — |
| `/room/:id/player` | `player` | `pages/Player.vue` | — |
| `/room/:id/control` | `control` | `pages/Control.vue` | — |
| `/login` | `login` | `pages/Login.vue` | — |
| `/register` | `register` | `pages/Register.vue` | — |
| `/account` | `account` | inline `{ render: () => null }` | `requiresAuth`; `beforeEnter` opens the account dialog and redirects to the previous page or `/` |
| `/admin` | `admin` | `pages/Admin.vue` | `requiresAuth`, `requiresAdmin` |
| `/privacy` | `privacy` | `pages/Privacy.vue` | — |
| `/docs` | — | redirect → `/docs/scalar/rest` | — |
| `/docs/scalar` | — | redirect → `/docs/scalar/rest` | — |
| `/docs/scalar/rest` | `docs-scalar-rest` | `pages/DocsScalarRest.vue` | — |
| `/docs/scalar/ws` | `docs-scalar-ws` | `pages/DocsScalarWs.vue` | — |
| `/docs/redoc` | — | redirect → `/docs/redoc/rest` | — |
| `/docs/redoc/rest` | `docs-redoc-rest` | `pages/DocsRedocRest.vue` | — |
| `/docs/redoc/ws` | `docs-redoc-ws` | `pages/DocsRedocWs.vue` | — |
| `/docs/rest`, `/docs/ws` | — | redirects → Scalar equivalents | legacy |
| `/docs2`, `/docs2/rest`, `/docs2/ws` | — | redirects → Redoc equivalents | legacy |
| `/terms` | `terms` | `pages/Terms.vue` | — |
| `/imprint` | `imprint` | `pages/Imprint.vue` | — |

### `/account` entry point

`beforeEnter(to, from)`:

1. `useAccountDialogStore().show()` — the dialog opens over whatever page is
   shown next.
2. `back = from.fullPath`.
3. If there is no previous route name, `back === to.path`, or `back` starts with
   `/login` or `/register`, redirect to `{ path: '/' }`; otherwise redirect to
   `{ path: back }`. The URL therefore never remains on `/account`. The comment
   notes the route is kept for bookmarks and the OIDC link flow, and that the
   server's link callback answers JSON without redirecting.

### Global guards

`router.beforeEach(async (to))`:

- Records `navigationStartedAt = Date.now()` (module-level, used by `afterEach`).
- Public routes (`!to.meta.requiresAuth`) pass immediately.
- Otherwise it reads `useSession()`; if `session.value.status !== 'logged-in'`
  it awaits `fetchMe()`. A rejected `fetchMe()` (failed `GET /api/me`) is caught
  and treated as logged out. Still not logged in → redirect
  `{ path: '/login', query: { redirect: to.fullPath } }`. The decision lives in
  `router/auth-guard.ts` (`authorizeRoute`), so the guard never rejects navigation.
- `to.meta.requiresAdmin` and `session.value.role !== 'admin'` → the same login
  redirect (not a 403 page).
- Otherwise pass.

`router.afterEach((to))` calls `logRouteNavigation(name, durationMs, slug)` from
`telemetry/events`. `name` is `to.name` when it is a string, else `'unknown'`;
`slug` is `to.params.id` (first element if array, only when a string). The raw
path is never logged.

## Cross-cutting notes

- The shell has no loading state: `AccountControls` renders its own skeleton
  until the session is known.
- The footer links are the only navigation into the docs pages; the docs pages
  hide the shell header/footer through `isBare`.
- `myRooms.show()` is reachable from the account menu (`AccountControls`), not
  from the shell.
