# HTTP API flows

> **Status:** this page records the drift found before the spec fix in commit `0d22ab5`, which corrected the description and security mismatches and documented `GET /api/thumbnails/{key}` (34 paths now). See [findings.md](../../findings.md).


How every HTTP endpoint of bakawatch is mounted, authenticated, rate limited, executed,
and which web code calls it.

Scope: the routes built in `crates/api/src/app.rs` (`build_api_router`, `surface`), the
routes the binary mounts in `src/main.rs` (the WebSocket upgrade, the OTLP proxy, the SPA),
and the handlers they reach in `crates/api`, `crates/auth`, `crates/realtime`,
`crates/media`, `crates/store`, `crates/ws`, and the web callers in `web/src`.

Files:

- [router-and-layers.md](router-and-layers.md) — how the router is assembled, middleware
  order, the session cookie, the RFC 9457 problem format, the origin guard, and every
  rate-limit layer.
- [auth-account.md](auth-account.md) — `POST /api/auth/{register,login,logout}`,
  `GET /api/auth/policy`, `GET /api/me`, `POST /api/account/password`,
  `POST /api/account/display-name`, `DELETE /api/account`.
- [oidc.md](oidc.md) — `GET /api/auth/oidc/{login,callback}`, `GET`/`DELETE /api/auth/oidc/link`.
- [admin-and-listings.md](admin-and-listings.md) — `GET /api/admin/users`,
  `PATCH /api/admin/users/{uid}`, `GET /api/admin/rooms`, `GET /api/me/rooms`.
- [rooms.md](rooms.md) — `DELETE /api/rooms/{id}`, `PATCH /api/rooms/{id}/settings`,
  `PUT /api/rooms/{id}/participants/{userId}/role`,
  `POST /api/rooms/{id}/participants/{userId}/kick`.
- [playlist.md](playlist.md) — the seven `/api/rooms/{id}/playlist/...` mutations.
- [media.md](media.md) — `GET`/`HEAD /api/media/proxy/{token}`, the local-file routes,
  `GET /api/thumbnails/{key}`, `POST /api/media/check`, `POST /api/media/local`.
- [system-and-websocket.md](system-and-websocket.md) — `GET /api/health`, `GET /api/ready`,
  the served OpenAPI/AsyncAPI documents, `GET /api/ws`, the OTLP proxy, the SPA and the
  `/api` 404 fallback.
- [background-jobs.md](background-jobs.md) — the work an HTTP request can enqueue: the
  resolve queue, duration and thumbnail probes, stale-upstream refresh, abandoned-lease
  reclaim, and the room sweep.

The data layout is summarised in `docs/data-model.md`, configuration in
`docs/configuration.md`, and the buffering/wait rules in `docs/buffering-wait.md`.

## Endpoint index

44 API endpoints are mounted (38 REST operations, each documented in `src/docs/openapi.yaml`,
plus 6 that the document does not list). One SPA catch-all serves everything outside `/api`.
"Auth" is what the handler itself requires; `—` means the route is anonymous (a capability
token may still be required, noted per file). "Rate" is the tower-governor layer installed
on the route, if any.

| # | Method | Path | Purpose | Auth | Rate | Handler entry | In openapi.yaml |
|---|--------|------|---------|------|------|---------------|-----------------|
| 1 | POST | `/api/auth/register` | Create a local account and log in | anonymous (`LOCAL_AUTH_ENABLED`) | — (register is not throttled) | `routes/auth.rs:register` | yes |
| 2 | POST | `/api/auth/login` | Username + password login | anonymous | login throttle (10/IP, 5/user per 900 s) | `routes/auth.rs:login` | yes |
| 3 | POST | `/api/auth/logout` | Destroy the session | anonymous handler | — | `routes/auth.rs:logout` | yes |
| 4 | GET | `/api/auth/policy` | Password minimum | anonymous | — | `routes/auth.rs:policy` | yes |
| 5 | GET | `/api/me` | Session identity and rights | session or anonymous | — | `routes/me.rs:me` | yes |
| 6 | GET | `/api/me/rooms` | Rooms owned by the account | session | — | `routes/my_rooms.rs:list_my_rooms` | yes |
| 7 | POST | `/api/account/password` | Add/change password, revoke other sessions | session | — | `routes/account_routes.rs:change_password` | yes |
| 8 | POST | `/api/account/display-name` | Set/clear account display name | session | — | `routes/account_display.rs:set_display_name` | yes |
| 9 | DELETE | `/api/account` | Delete the account | session | — | `routes/account_delete.rs:delete_account` | yes |
| 10 | GET | `/api/auth/oidc/login` | Start OIDC login, 302 to IdP | anonymous | — | `routes/oidc_routes.rs:login` | yes |
| 11 | GET | `/api/auth/oidc/callback` | Finish OIDC login or link | anonymous (session holds state) | — | `routes/oidc_routes.rs:callback` | yes |
| 12 | GET | `/api/auth/oidc/link` | Start linking an identity, 302 to IdP | session | — | `routes/oidc_link.rs:link` | yes |
| 13 | DELETE | `/api/auth/oidc/link` | Unlink an identity | session | — | `routes/oidc_link.rs:unlink` | yes |
| 14 | GET | `/api/admin/users` | Admin user list | session, site admin | — | `routes/admin.rs:list_users` | yes |
| 15 | PATCH | `/api/admin/users/{uid}` | Set site role / disabled | session, site admin | — | `routes/admin.rs:patch_user` | yes |
| 16 | GET | `/api/admin/rooms` | Admin room list | session, site admin | — | `routes/admin_rooms.rs:list_rooms` | yes |
| 17 | DELETE | `/api/rooms/{id}` | Delete a room | session owner, anonymous owner pair, or site admin | — | `routes/rooms/mod.rs:delete_room_handler` | yes |
| 18 | PATCH | `/api/rooms/{id}/settings` | Change room settings, rename slug | per-field room role | — | `routes/rooms/settings.rs:patch_room_settings` | yes |
| 19 | PUT | `/api/rooms/{id}/participants/{userId}/role` | Change a participant role | room owner | — | `routes/rooms/role.rs:update_participant_role` | yes |
| 20 | POST | `/api/rooms/{id}/participants/{userId}/kick` | Remove a participant | room owner, or moderator for guests | — | `routes/rooms/kick.rs:kick_participant` | yes |
| 21 | POST | `/api/rooms/{id}/playlist/items` | Queue a remote URL | room owner/moderator | — | `routes/playlist/add.rs:add_url_handler` | yes |
| 22 | POST | `/api/rooms/{id}/playlist/items/local` | Queue a provider-held local file | room owner/moderator | — | `routes/playlist/add.rs:add_local_handler` | yes |
| 23 | PATCH | `/api/rooms/{id}/playlist/items/{itemId}` | Rename an item | room owner/moderator | — | `routes/playlist/edit.rs:rename_handler` | yes |
| 24 | DELETE | `/api/rooms/{id}/playlist/items/{itemId}` | Remove an item | room owner/moderator | — | `routes/playlist/edit.rs:remove_handler` | yes |
| 25 | POST | `/api/rooms/{id}/playlist/items/{itemId}/retry` | Re-run the resolver | room owner/moderator | — | `routes/playlist/edit.rs:retry_handler` | yes |
| 26 | POST | `/api/rooms/{id}/playlist/items/{itemId}/move` | Move an item | room owner/moderator | — | `routes/playlist/edit.rs:move_handler` | yes |
| 27 | POST | `/api/rooms/{id}/playlist/import` | Import preview entries | room owner/moderator | — | `routes/playlist/import.rs:import_handler` | yes |
| 28 | GET | `/api/media/proxy/{token}` | Fetch upstream media through a proxy token | token capability | IP 2400/min + token 1200/min | `media/proxy/handler.rs:proxy_handler` | yes |
| 29 | HEAD | `/api/media/proxy/{token}` | Same, headers only | token capability | IP 2400/min + token 1200/min | `media/proxy/handler.rs:proxy_handler` | yes |
| 30 | GET | `/api/media/local/{id}` | Local-file byte range | `vt` + `uid` capability, IP-bound | IP 2400/min + viewer 1200/min | `routes/local_range.rs:local_range_handler` | yes |
| 31 | HEAD | `/api/media/local/{id}` | Same, headers only | `vt` + `uid` capability, IP-bound | IP 2400/min + viewer 1200/min | `routes/local_range.rs:local_range_handler` | yes |
| 32 | GET | `/api/media/local/{id}/hls` | HLS master playlist | `vt` + `uid` capability, IP-bound | IP 2400/min + viewer 1200/min | `routes/local_hls.rs:master_handler` | yes |
| 33 | GET | `/api/media/local/{id}/hls/{variantId}` | HLS variant playlist | `vt` + `uid` capability, IP-bound | IP 2400/min + viewer 1200/min | `routes/local_hls.rs:variant_handler` | yes |
| 34 | POST | `/api/media/check` | Playability probe | anonymous | IP 10/min | `routes/media_check.rs:check_handler` | yes |
| 35 | POST | `/api/media/local` | Always `410` (no uploads) | anonymous | — | `routes/local.rs:local_upload_disabled` | yes |
| 36 | GET | `/api/health` | Liveness + metrics | anonymous | — | `routes/health.rs:health` | yes |
| 37 | GET | `/api/ready` | Readiness (drain + Valkey) | anonymous | — | `routes/health.rs:ready` | yes |
| 38 | GET | `/api/thumbnails/{key}` | Serve a cached thumbnail JPEG | anonymous (cache key) | — | `routes/thumbnails.rs:serve_thumbnail` | **no** |
| 39 | GET | `/api/openapi.yaml` | The HTTP document | anonymous | — | `src/openapi.rs:openapi_yaml` | **no** (serves itself) |
| 40 | GET | `/api/asyncapi.yaml` | The WebSocket document | anonymous | — | `src/openapi.rs:asyncapi_yaml` | **no** (serves itself) |
| 41 | GET | `/api/ws` | WebSocket upgrade | anonymous, session optional | — (per-message buckets are in-process) | `crates/ws/src/lib.rs:router` → `transport::ws_handler` | **no** (in asyncapi.yaml) |
| 42 | POST | `/api/otlp/v1/traces` | Browser OTLP traces proxy | anonymous | IP 120/min | `routes/otlp.rs:build_router` | **no** |
| 43 | POST | `/api/otlp/v1/logs` | Browser OTLP logs proxy | anonymous | IP 120/min | `routes/otlp.rs:build_router` | **no** |
| 44 | any | every other path | SPA bundle (release) or Vite dev proxy (debug) | anonymous | — | `src/web.rs:spa_router` | n/a |

Not an endpoint: `api_not_found` (`crates/api/src/app.rs`) is the `/api` fallback; every
unmatched `/api/*` path answers a `404` problem body.

## Router assembly

```mermaid
flowchart TB
  subgraph binary["src/app.rs build_app"]
    HS["http_span middleware"] --> PN["problem normalizer"]
    PN --> OG["origin guard (surface)"]
    OG --> A["/api nest"]
    OG --> WS["GET /api/ws"]
    PN --> OTLP["/api/otlp/v1/traces + logs"]
    PN --> SPA["SPA catch-all"]
  end
  subgraph api["crates/api app.rs build_api_router"]
    A --> H["health: /health /ready"]
    A --> D["docs: /openapi.yaml /asyncapi.yaml"]
    A --> P["proxy: /media/proxy/{token}"]
    A --> T["thumbnails: /thumbnails/{key}"]
    A --> L["local: POST /media/local"]
    A --> C["media check: POST /media/check"]
    A --> R["local range: /media/local/{id}"]
    A --> HL["local hls: /media/local/{id}/hls..."]
    A --> S["session layer: auth group"]
    S --> G["register login logout policy me me/rooms account oidc rooms playlist admin"]
  end
```

Order of execution for one request (outermost first):

1. `bakawatch_telemetry::http_span::http_span_middleware` — one `http.server` span
   (`src/main.rs`, outermost, so it covers every route).
2. `problem_normalizer` with `PROBLEM_EXEMPT_PATHS` (`crates/api/src/routes/http_problem.rs`),
   applied in `src/app.rs:build_app` over the API, WS, OTLP and SPA routes:
   rewrites non-problem error bodies into problem bodies; skips `HEAD` and `/api/health`,
   `/api/ready`.
3. `origin_guard::guard_middleware` (`crates/api/src/routes/origin_guard.rs`): rejects
   cross-origin `POST`/`PUT`/`PATCH`/`DELETE` when `PUBLIC_DOMAIN` is set.
4. Route match. The auth group additionally runs `session_layer`
   (`crates/api/src/session.rs`), and each media route runs its governor layers before the
   handler.
5. Handler, then the response travels back out through the same layers.

The OTLP proxy and the SPA are merged after `surface`, so the origin guard does not apply to
them. The problem normalizer does apply to them; the OTLP routes carry their own body cap
and rate limit, and the SPA has neither.

## Auth model in one paragraph

Authentication is the `bakawatch_session` cookie (`crates/api/src/session.rs`), a
`tower-sessions` record stored in Valkey at `session:{id}` with a sliding 30-day expiry and a
`user:{uid}:sessions` index for revocation. `bakawatch_auth::caller::session_account` maps
the session's `uid` to an account row and treats a disabled or missing account as anonymous.
Room-level authorization is separate: the session account (or the browser-kept anonymous
`userId` + `userSecret` pair, verified against `room:{id}:identity`) is the caller, and the
room role (`owner`, `moderator`, `guest`) decides mutations. Site admins gain no room role;
they only pass the explicit site-admin checks (room deletion, admin routes, the YouTube
IFrame setting).

## Check against `src/docs/openapi.yaml`

The document lists 33 paths and 38 operations. All 38 exist and are mounted with the same
method, path shape, and parameter names. Differences found:

| Endpoint | Finding |
|----------|---------|
| `GET /api/media/proxy/{token}`, `HEAD` | Code answers `403` for an SSRF-blocked upstream URL (`Forbidden upstream`) and for a blocked redirect (`Forbidden redirect`); the document lists no `403` for these operations. |
| `GET`/`HEAD /api/media/local/{id}` | The document lists `application/problem+json` bodies for the error statuses of `HEAD`. For handler-level errors the handler returns a bodiless status (`crates/api/src/routes/local_range.rs:error`) and the normalizer skips `HEAD`, so those answers have no body. |
| `HEAD /api/media/proxy/{token}` | Same as above: handler-level errors are bare statuses (`proxy_error_response` with `head_only`), while the document describes problem bodies. |
| `POST /api/rooms/{id}/participants/{userId}/kick` | The document marks `requestBody` `required: true`; the handler accepts an absent body (`Bytes` empty → `ParticipantKickRequest::default()`). |
| `PATCH /api/rooms/{id}/settings` | The document marks `requestBody` `required: true`; the handler also accepts an empty body and reads it as `{}`. |
| `DELETE /api/auth/oidc/link` | The `400` description says "Last login method, or unknown provider"; the code maps an unknown provider to `404 unknown_provider`, and `400` is only `last_login_method`. |
| Session-protected operations | They are documented with `security: - sessionCookie: []`, which reads as "cookie required". The room and playlist mutations also accept the anonymous `identity` body pair instead of a cookie (`crates/realtime/src/playlist/rest/auth.rs`, `crates/realtime/src/room/moderation.rs`), and `DELETE /api/rooms/{id}` likewise. The document does not express that alternative. |
| `GET /api/thumbnails/{key}` | Mounted (`crates/api/src/app.rs` merges `thumbnails::router()`), not in the document. |
| `GET /api/openapi.yaml`, `GET /api/asyncapi.yaml` | Mounted by `src/openapi.rs`, not described in the document itself. |
| `GET /api/ws` | Mounted by the binary (`crates/ws/src/lib.rs`), documented in `src/docs/asyncapi.yaml` channel `api_ws`, not in the OpenAPI document. |
| `POST /api/otlp/v1/traces`, `POST /api/otlp/v1/logs` | Mounted by the binary when `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT` is set (`routes/otlp.rs`), not in the document. |
| `POST /api/media/check` | Documented unconditionally; mounted only when a yt-dlp handle was built (otherwise `/api/media/check` is a `404` problem). |
| SPA catch-all | Serves `index.html` (release) or proxies the Vite dev server (debug) for every non-`/api` path; not part of the API document. |

Extractor failures are not documented per operation: a malformed JSON body makes axum reject
before the handler, and `problem_normalizer` rewrites that answer into a problem body whose
code comes from the status (`bad_request`, `unprocessable_entity`, `unsupported_media_type`,
`payload_too_large`). No explicit body-size limit is configured, so axum's default applies.

Rate-limit values are documented in prose (for example "Over the 10/min per-IP limit" on
`/api/media/check`); no machine-readable `429` header contract exists.
