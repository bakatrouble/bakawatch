# Router

Source: `web/src/router/index.ts`.

`routes` is exported (the full table, usable by tests/tools); `router` is created
with `createWebHistory()` (HTML5 history, no hash routing) and used by
`web/src/main.ts` (`app.use(router)`).

Every page component is loaded lazily with a dynamic `import()`, so each route
is its own chunk except `/account`, whose component is an inline
`{render: () => null}`.

## Route table

| Path | Name | Component / target | `meta` | Notes |
| --- | --- | --- | --- | --- |
| `/` | `landing` | `pages/Landing.vue` | — | |
| `/room/:id` | `room` | `pages/Room.vue` | — | `:id` is the slug of an existing room (rooms are created over REST before this route opens). |
| `/room/:id/embed` | `embed` | `pages/Embed.vue` | — | The page joins with `sessionKind: 'embed'`. |
| `/room/:id/player` | `player` | `pages/Player.vue` | — | Identity handover in the URL hash; the page joins with `sessionKind: 'player'`. |
| `/room/:id/control` | `control` | `pages/Control.vue` | — | Identity handover in the URL hash; the page joins with `sessionKind: 'control'`. |
| `/login` | `login` | `pages/Login.vue` | — | |
| `/register` | `register` | `pages/Register.vue` | — | |
| `/account` | `account` | inline render-null component | `requiresAuth` | Entry point only; `beforeEnter` opens the account dialog and replaces the route. |
| `/admin` | `admin` | `pages/Admin.vue` | `requiresAuth`, `requiresAdmin` | |
| `/privacy` | `privacy` | `pages/Privacy.vue` | — | |
| `/docs` | — | redirect `/docs/scalar/rest` | — | |
| `/docs/scalar` | — | redirect `/docs/scalar/rest` | — | |
| `/docs/scalar/rest` | `docs-scalar-rest` | `pages/DocsScalarRest.vue` | — | |
| `/docs/scalar/ws` | `docs-scalar-ws` | `pages/DocsScalarWs.vue` | — | |
| `/docs/redoc` | — | redirect `/docs/redoc/rest` | — | |
| `/docs/redoc/rest` | `docs-redoc-rest` | `pages/DocsRedocRest.vue` | — | |
| `/docs/redoc/ws` | `docs-redoc-ws` | `pages/DocsRedocWs.vue` | — | |
| `/docs/rest` | — | redirect `/docs/scalar/rest` | — | Former URL. |
| `/docs/ws` | — | redirect `/docs/scalar/ws` | — | Former URL. |
| `/docs2` | — | redirect `/docs/redoc/rest` | — | Former URL. |
| `/docs2/rest` | — | redirect `/docs/redoc/rest` | — | Former URL. |
| `/docs2/ws` | — | redirect `/docs/redoc/ws` | — | Former URL. |
| `/terms` | `terms` | `pages/Terms.vue` | — | |
| `/imprint` | `imprint` | `pages/Imprint.vue` | — | |

There is no catch-all route: an unknown path matches nothing and Vue Router
renders an empty view (the route is still logged by `afterEach` with
`name: 'unknown'`).

### Redirect graph

```mermaid
flowchart LR
    docs["/docs and /docs/scalar"] --> scalarRest["/docs/scalar/rest"]
    docsRest["/docs/rest"] --> scalarRest
    docsWs["/docs/ws"] --> scalarWs["/docs/scalar/ws"]
    redoc["/docs/redoc"] --> redocRest["/docs/redoc/rest"]
    docs2["/docs2"] --> redocRest
    docs2Rest["/docs2/rest"] --> redocRest
    docs2Ws["/docs2/ws"] --> redocWs["/docs/redoc/ws"]
```

## `/account` entry route

`beforeEnter(to, from)`:

1. `useAccountDialogStore().show()` — opens the global account dialog.
2. `back = from.fullPath`.
3. Redirect `/` when there is no `from.name`, when `back === to.path`, or when
   `back` starts with `/login` or `/register`; otherwise redirect to `back`.

The route is kept for bookmarks and the OIDC link flow; the OIDC callback on the
server answers JSON and never redirects anywhere.

## Global guard

```mermaid
flowchart TD
    A["navigation starts"] --> B["navigationStartedAt = Date.now()"]
    B --> C{"to.meta.requiresAuth?"}
    C -- no --> OK["return true"]
    C -- yes --> D["useSession()"]
    D --> E{"session.status === 'logged-in'?"}
    E -- no --> F["await fetchMe()"]
    E -- yes --> G{"to.meta.requiresAdmin?"}
    F -- rejects --> R
    F --> G2{"now logged in?"}
    G2 -- no --> R["redirect /login?redirect=<fullPath>"]
    G2 -- yes --> G
    G -- no --> OK
    G -- yes --> H{"session.role === 'admin'?"}
    H -- yes --> OK
    H -- no --> R
    OK --> Z["afterEach: logRouteNavigation"]
    R --> Z
```

`beforeEach` behaviour in detail:

- Always records `navigationStartedAt = Date.now()` first, even for public
  routes, because `afterEach` measures against it.
- Public routes return `true` immediately; no session fetch.
- Protected routes: `useSession()` (the composable wrapper, not the store
  directly). If the current status is not `'logged-in'`, it awaits `fetchMe()`
  (**`GET /api/me`**) — it does not use `ensureKnown`, so every anonymous
  attempt at a protected route makes one request.
- Still not logged in → `{path: '/login', query: {redirect: to.fullPath}}`.
- `requiresAdmin` with `session.role !== 'admin'` → the same login redirect
  (there is no dedicated "not allowed" page).
- Otherwise `true`.

`fetchMe` rejects on a network/HTTP failure; the guard does not catch it, so the
guard's promise rejects and the navigation fails instead of redirecting. (This is
what the code does; there is no try/catch in the guard.)

`router.afterEach`:

- `name = typeof to.name === 'string' ? to.name : 'unknown'`.
- `id` = `to.params.id`, first element when it is an array, else `undefined` for
  non-string values.
- `logRouteNavigation(name, Date.now() - navigationStartedAt, roomId)` — the
  route **name** and the raw room slug only; the path is never logged raw.

`navigationStartedAt` is a module-level `let` declared after the hooks are
registered; the callbacks run after module evaluation, so the binding is
initialised by then.

## Redirect chains

`/docs` → `/docs/scalar/rest` and `/docs/scalar` → `/docs/scalar/rest` are single
hops. `/docs/redoc` → `/docs/redoc/rest`. The legacy `/docs/rest`, `/docs/ws`,
`/docs2`, `/docs2/rest` and `/docs2/ws` point straight at their current
replacements, so no chain is longer than one redirect.
