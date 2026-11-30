# Router

Source: `web/packages/app/src/router/index.ts`.

`routes` is exported (the full table, usable by tests/tools); `router` is created
with `createWebHistory()` (HTML5 history, no hash routing) and used by
`web/packages/app/src/main.ts` (`app.use(router)`).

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
| `/account` | `account` | inline render-null component | `requiresAuth` | Entry point only; `beforeEnter` opens the account dialog and replaces the route. |
| `/admin` | `admin` | `pages/Admin.vue` | `requiresAuth`, `requiresAdmin` | |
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
3. Redirect `/` when there is no `from.name` or when `back === to.path`;
   otherwise redirect to `back`.

The route is kept for bookmarks and the OIDC link flow; the OIDC callback on the
server answers JSON and never redirects anywhere.

## Global guard

```mermaid
flowchart TD
    A["navigation starts"] --> B["navigationStartedAt = Date.now()"]
    B --> C{"to.meta.requiresAuth?"}
    C -- no --> OK["return true"]
    C -- yes --> D{"session.status === 'logged-in'?"}
    D -- no --> F["await fetchMe(); a rejection counts as logged out"]
    D -- yes --> G{"to.meta.requiresAdmin?"}
    F --> G2{"now logged in?"}
    G2 -- no --> R["openLogin(to.fullPath); redirect to /"]
    G2 -- yes --> G
    G -- no --> OK
    G -- yes --> H{"session.role === 'admin'?"}
    H -- yes --> OK
    H -- no --> HOME["redirect to /"]
    OK --> Z["afterEach: logRouteNavigation"]
    R --> Z
    HOME --> Z
```

`beforeEach` behaviour in detail:

- Always records `navigationStartedAt = Date.now()` first, even for public
  routes, because `afterEach` measures against it.
- Public routes return `true` immediately; no session fetch.
- Protected routes: `authorizeRoute(to, useSession(), openLogin)`
  (`web/packages/app/src/router/auth-guard.ts`). If the current status is not `'logged-in'`,
  it awaits `fetchMe()` (**`GET /api/me`**); it does not use `ensureKnown`, so
  every anonymous attempt at a protected route makes one request.
- A failed `fetchMe()` is caught and counts as logged out, so navigation never
  rejects.
- Still not logged in → the login modal opens with `to.fullPath` as the page to
  return to (`useAuthModalStore().openLogin(target)`), and the guard returns
  `{path: '/'}`. A successful login in the modal pushes the remembered page
  (`takeAfterLogin()`); closing the modal forgets it.
- `requiresAdmin` with `session.role !== 'admin'` → `{path: '/'}` without the
  modal (the visitor is logged in).
- Otherwise `true`.

## Redirect chains

`/docs` → `/docs/scalar/rest` and `/docs/scalar` → `/docs/scalar/rest` are single
hops. `/docs/redoc` → `/docs/redoc/rest`. The legacy `/docs/rest`, `/docs/ws`,
`/docs2`, `/docs2/rest` and `/docs2/ws` point straight at their current
replacements, so no chain is longer than one redirect.
