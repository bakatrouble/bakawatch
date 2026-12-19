# App shell and bootstrap

Source: `web/app/main.ts`, `web/app/App.vue`, `web/app/router/index.ts`,
`web/app/stores/account-dialog.ts`, `web/app/stores/auth-modal.ts`,
`web/app/stores/my-rooms.ts`, `web/app/stores/settings-dialog.ts`.

## `main.ts` — bootstrap

```ts
import { PiniaColada } from '@pinia/colada';
import { createPinia } from 'pinia';
import { createApp } from 'vue';
import App from './App.vue';
import { router } from './router';
import '@bakawatch/ui/style.css';
import { isTelemetryEnabled } from '@bakawatch/shared/telemetry/gate.ts';
```

Steps, in order:

1. `createApp(App)` creates the application instance from `App.vue`.
2. `createPinia()` creates the Pinia instance; `app.use(pinia)` registers it.
   `stores/*` are only usable after this.
3. `app.use(PiniaColada)` registers the Pinia Colada query/mutation cache with
   default options (5 s stale time, refetch on mount/focus/reconnect, per the
   code comment; no custom plugins).
4. `app.use(router)` registers the vue-router instance exported by
   `router/index.ts`. Route components are lazy `import()` functions, so each
   page is its own chunk.
5. `app.mount('#app')` mounts into the `#app` element of `web/index.html`.
6. **Telemetry (after mount).** Runs after `app.mount('#app')`, never before the first
   render. When `isTelemetryEnabled()` is true it imports
   `@bakawatch/api/http/telemetry.ts` and `@bakawatch/shared/telemetry/browser.ts`,
   calls `fetchTelemetryConfig()` (`GET /api/telemetry`), and calls
   `initBrowserTelemetry(app, router, config)` only when the answer's `dsn` is not `null`.
   The chain is not awaited. Events emitted before the SDK starts are dropped.

Bootstrap sequence:

```mermaid
sequenceDiagram
    participant HTML as "index.html"
    participant Main as "main.ts"
    participant Vue as "Vue app"
    participant Gate as "telemetry/gate.ts"
    participant Sdk as "telemetry/browser.ts (chunk)"
    HTML->>Main: load module
    Main->>Vue: createApp(App)
    Main->>Vue: use(pinia)
    Main->>Vue: use(PiniaColada)
    Main->>Vue: use(router)
    Main->>Vue: mount('#app')
    Vue->>Vue: App.vue setup + router-view
    Main->>Gate: isTelemetryEnabled()
    alt telemetry enabled
        Main-)Sdk: dynamic import + fetchTelemetryConfig() (not awaited)
        Sdk-->>Main: initBrowserTelemetry(app, router, config) when dsn is set
    end
```

Error handling: `fetchTelemetryConfig` catches its own errors and answers `null`
(telemetry stays off). `main.ts` adds no handler to the telemetry promise chain, so a
rejected import surfaces as an unhandled rejection; `initBrowserTelemetry` wraps its
start in `guarded(...)`. A failure in any `app.use` or in `mount` propagates as an
uncaught error.

## `App.vue` — application shell

Imports `TooltipProvider`, `Toaster`, `computed`, `useRoute`, the favicon SVG, `AccountControls`,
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
tooltip-provider
└─ div.app-root.app-shell
   ├─ header            v-if !isBare
   │  └─ div.app-header-inner
   │     ├─ router-link "/" (logo + "bakawatch")
   │     └─ nav[aria-label=account] > AccountControls
   ├─ div.flex-1 > router-view
   ├─ footer            v-if !isBare
   │  └─ div.app-footer-inner
   │     └─ p "© 2026 bakawatch"
   ├─ AuthModal
   ├─ AccountDialog     v-model:open = accountDialog.open
   ├─ MyRoomsDialog     v-model:open = myRooms.open
   ├─ SettingsDialog    v-model:open = settingsDialog.open
   └─ teleport > Toaster  bottom-center; body, or the fullscreen element while one is open
```

Scoped styles: `.app-root` is a full-height flex column with
`bg-background text-foreground`; `.app-header-inner` is a 3 rem (h-12) bar
capped at `max-w-5xl`; `.app-footer-inner` is a wrapped row of muted small text. The
copyright line ends with the build's short git revision (`BuildRevision`, seven
characters, full value in the `title`), the same as the room footer.

Dialog pattern: each dialog receives `open` and emits `update:open`; because the
store ref is passed with `v-model:open`, a close inside the dialog writes
`store.open = false`. `AccountDialog` and `MyRoomsDialog` also emit
`update:open` directly. The dialogs are always mounted; `Dialog` renders
nothing while closed.

Toasts: `App.vue` mounts one `Toaster` (`web/app/components/ui/sonner`, a
vue-sonner wrapper) at `bottom-center`, teleported to `body`, or to the
fullscreen element while the player is fullscreen, since the body is not shown
then. Any module calls vue-sonner's `toast(...)` directly; there is no store.

Component tree of the shell:

```mermaid
flowchart TB
    app["App.vue"] --> tip["TooltipProvider"]
    app --> shell["div.app-root"]
    app --> toaster["Toaster (teleported)"]
    shell --> header["header (when !isBare)"]
    header --> acct["AccountControls"]
    shell --> rv["router-view"]
    shell --> footer["footer (when !isBare)"]
    shell --> auth["AuthModal"]
    shell --> accountDlg["AccountDialog"]
    shell --> roomsDlg["MyRoomsDialog"]
    shell --> settingsDlg["SettingsDialog"]
    auth --> authSignIn["AuthSignIn"]
    auth --> authSignUp["AuthSignUp"]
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
- `openLogin(target?)` sets `mode = 'login'`, `open = true`, and keeps the page
  to return to after a login (`takeAfterLogin()`; cleared on close).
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
| `/account` | `account` | inline `{ render: () => null }` | `requiresAuth`; `beforeEnter` opens the account dialog and redirects to the previous page or `/` |
| `/admin` | `admin` | `pages/Admin.vue` | `requiresAuth`, `requiresAdmin` |
| `/docs` | — | redirect → `/docs/scalar/rest` | — |
| `/docs/scalar` | — | redirect → `/docs/scalar/rest` | — |
| `/docs/scalar/rest` | `docs-scalar-rest` | `pages/DocsScalarRest.vue` | — |
| `/docs/scalar/ws` | `docs-scalar-ws` | `pages/DocsScalarWs.vue` | — |
| `/docs/redoc` | — | redirect → `/docs/redoc/rest` | — |
| `/docs/redoc/rest` | `docs-redoc-rest` | `pages/DocsRedocRest.vue` | — |
| `/docs/redoc/ws` | `docs-redoc-ws` | `pages/DocsRedocWs.vue` | — |
| `/docs/rest`, `/docs/ws` | — | redirects → Scalar equivalents | legacy |
| `/docs2`, `/docs2/rest`, `/docs2/ws` | — | redirects → Redoc equivalents | legacy |

### `/account` entry point

`beforeEnter(to, from)`:

1. `useAccountDialogStore().show()` — the dialog opens over whatever page is
   shown next.
2. `back = from.fullPath`.
3. If there is no previous route name or `back === to.path`, redirect to
   `{ path: '/' }`; otherwise redirect to `{ path: back }`. The URL therefore never remains on `/account`. The comment
   notes the route is kept for bookmarks and the OIDC link flow, and that the
   server's link callback answers JSON without redirecting.

### Global guards

`router.beforeEach(async (to))`:

- Records `navigationStartedAt = Date.now()` (module-level, used by `afterEach`).
- Public routes (`!to.meta.requiresAuth`) pass immediately.
- Otherwise it reads `useSession()`; if `session.value.status !== 'logged-in'`
  it awaits `fetchMe()`. Only a 401 from `GET /api/me` (`ApiError`
  `not-authenticated`) means logged out: the login modal opens with `to.fullPath`
  as the page to return to, and the guard redirects to `{ path: '/' }`. Any other
  failed lookup (5xx, no answer) lets the session route through, and the error is
  logged; an admin route still redirects to `/` without the modal, since the
  unknown session has no admin role. The decision lives in `router/auth-guard.ts`
  (`authorizeRoute`), so the guard never rejects navigation.
- `to.meta.requiresAdmin` and `session.value.role !== 'admin'` → redirect to
  `{ path: '/' }` without the modal (not a 403 page).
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
