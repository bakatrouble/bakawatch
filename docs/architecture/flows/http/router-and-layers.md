# Router, layers, sessions, problems, rate limits

Everything that happens before a handler runs, and the shared shapes every handler answers
with.

## Where the router is built

`src/app.rs:build_app` (the library, so the binary and the root tests share it) assembles
the served router:

1. `bakawatch_api::config::ApiConfig` is filled from `ServeArgs` (`api`, `auth`, `media`).
2. `build_api_router` (`crates/api/src/app.rs`) builds the `/api` nest and its 404 fallback.
3. `bakawatch_ws::router(ws_state)` adds `GET /api/ws`.
4. `surface(&config.api, api.merge(ws))` wraps both in the origin guard
   (`crates/api/src/app.rs:surface`). It applies no problem normalizer.
5. `routes::otlp::router(...)` is merged after the guard (only when the OTLP endpoint is set).
6. `bakawatch::web::spa_router()` is merged.
7. `with_problem_layer` wraps everything merged so far (API, WS, OTLP and SPA), so every error
   answer is a problem body (SYNC-295).
8. `http_span_middleware` is layered over the whole result.

`serve_inner` also spawns the two startup background tasks before building the app
(`spawn_resolve_reclaim`, `spawn_room_sweep`; see [background-jobs.md](background-jobs.md)).

## What is mounted where

`build_api_router` merges these routers in this order, then sets `api_not_found` as the
`/api` fallback:

| Router | Routes | State | Session layer |
|--------|--------|-------|---------------|
| `health::router` | `GET /health`, `GET /ready` | `HealthState` (store, hub, yt-dlp, rate metrics) | no |
| `bakawatch::openapi::router` | `GET /openapi.yaml`, `GET /asyncapi.yaml` | none | no |
| `proxy::router_with_metrics` | `GET`/`HEAD /media/proxy/{token}` | `ProxyState` + rate layers | no |
| `thumbnails::router` | `GET /thumbnails/{key}` | `ThumbnailCache::shared()` | no |
| `local::router` | `POST /media/local` | none | no |
| `media_check::production_router_with_metrics` | `POST /media/check` | `ProductionDeps` + rate layer | no |
| `local_range::router` | `GET`/`HEAD /media/local/{id}` | `RangeService` + rate layers | no |
| `local_hls::router` | `GET /media/local/{id}/hls`, `.../{variantId}` | `RangeService` + rate layers | no |
| the auth group | 27 routes (see below) | per-router state | **yes** |

The media-check router is merged only when a `bakawatch_media::ytdlp::YtDlp` handle was
built in `src/main.rs:build_ytdlp`; without yt-dlp the route is absent and `/api/media/check`
falls through to the `/api` 404 fallback. The local range and HLS routers are merged when
`local_range::live_range_service(hub)` returns `Some`; the function returns `Some`
unconditionally.

The auth group (`crates/api/src/app.rs:auth_group`) merges `auth`, `me`, `my_rooms`,
`account_routes`, `oidc_routes`, `rooms`, `playlist`, `admin`, and `admin_rooms`, then applies
`session_layer(store, api.public_domain)`. Its routes:

- `auth`: `POST /auth/register`, `POST /auth/login`, `POST /auth/logout`, `GET /auth/policy`
- `me`: `GET /me`
- `my_rooms`: `GET /me/rooms`
- `account_routes`: `POST /account/password`, `POST /account/display-name`, `DELETE /account`
- `oidc_routes`: `GET /auth/oidc/login`, `GET /auth/oidc/callback`,
  `GET`/`DELETE /auth/oidc/link`
- `rooms`: `DELETE /rooms/{id}`, `PATCH /rooms/{id}/settings`,
  `PUT /rooms/{id}/participants/{userId}/role`,
  `POST /rooms/{id}/participants/{userId}/kick`
- `playlist`: seven `/rooms/{id}/playlist/...` routes
- `admin`: `GET /admin/users`, `PATCH /admin/users/{uid}`
- `admin_rooms`: `GET /admin/rooms`

Handlers read configuration once at startup: `AuthConfig` (`local_auth_enabled`,
`password_min_length`), `MeConfig` (`allow_anonymous`), `OidcConfig` (four OIDC values and
`enabled`), `WsConfig` (limits, allow list, Jellyfin servers, resolve pacing). No handler
reads the environment.

Outside `/api`, the binary mounts `GET /api/ws` (WebSocket upgrade), the two OTLP POST
paths, and the SPA router. The SPA is configured with `["/api/"]` as its API prefix, so it
never answers an `/api/*` path; those are handled by the nest or its 404 fallback.

## Session layer and cookie

`crates/api/src/session.rs`:

- cookie name `bakawatch_session` (`SESSION_COOKIE_NAME`);
- `HttpOnly`, `SameSite=Lax`, `Secure` when `PUBLIC_DOMAIN` is an `https://` URL or a bare
  host, off for unset or explicit `http://`;
- `Expiry::OnInactivity(30 days)` (`bakawatch_auth::session::SESSION_TTL_DAYS`);
- store `ValkeySessionStore` (`crates/auth/src/session/store.rs`) over the shared Valkey
  connection.

`ValkeySessionStore` maps `tower-sessions` operations to:

- `create` / `save`: one Lua step (`SESSION_WRITE_SCRIPT` / `SESSION_SAVE_SCRIPT`) that
  writes `session:{id}` with a TTL and, when the record carries `uid`, `SADD`s the id into
  `user:{uid}:sessions` and refreshes that index TTL (`USER_SESSIONS_TTL_SECS`);
- `load`: `GET session:{id}`, deserialises, and drops a record whose `expiry_date` has
  passed;
- `delete`: one Lua step that deletes the record and `SREM`s it from the owner index.

`bakawatch_auth::session::login_session` cycles the session id and stores `uid`;
`destroy_session` deletes the record. `crates/auth/src/session/accounts.rs:SessionAccounts`
implements the socket's `AccountResolver` on top of `caller::session_account`.

The WS route has its own copy of the session layer (`src/main.rs`), so a logged-in socket
resolves to its account on every `room:join`; `MaybeSession`
(`crates/ws/src/inbound/mod.rs`) tolerates a missing session.

## Identity resolution helpers

Used by many handlers, all in `crates/auth/src/caller.rs`:

- `session_user(session)` → the `uid` marker, or `None`;
- `session_account(store, session)` → `Option<AccountView>`; a missing row, unknown uid, or
  `disabled` account is `None` (anonymous); store errors propagate so callers fail closed;
- `session_caller` → the same, as `Caller::Account { user_id, site_role }`;
- `account_caller(site_role_from_str)` maps anything other than `"admin"` to
  `SiteRole::User`.

Room handlers build the caller themselves: the session account when present, otherwise
`Caller::Anonymous { user_id, user_secret }` from the request body, verified against the
argon2id hash in `room:{id}:identity` (`crates/realtime/src/identity`,
`stored_identity_matches`). `crates/realtime/src/room/moderation.rs:resolve_actor` is the
shared step for role and kick; the settings, playlist, and delete paths repeat the same
check inline.

## RFC 9457 problem responses

`crates/api/src/routes/http_problem.rs` is the only place problem bodies are built:

- `Content-Type: application/problem+json`;
- `type: bakawatch:problem:<code>` (`PROBLEM_TYPE_PREFIX`), the code percent-encoded when it
  contains bytes outside `[A-Za-z0-9-._~]`;
- `title`: the status reason phrase; `status`: the numeric status;
- `detail`: the handler message, omitted when absent;
- `error`: the same code as a plain string;
- `rooms`: only on the owned-rooms `400` of `DELETE /api/account`.

`problem_normalizer` (`with_problem_layer`) runs on every response of the assembled router.
It leaves success and redirect responses alone, skips `HEAD`, and skips `/api/health` and
`/api/ready`; anything else that is `4xx`/`5xx` without a problem content type has its body
dropped and is rebuilt with `status_code(status)` as the code (`413` → `payload_too_large`,
`404` → `not_found`, `405` → `method_not_allowed`, and so on). Non-body headers such as
`Retry-After` or `Content-Range` are preserved.

Codes emitted by handlers (the `error` member and the `type` suffix):

| Area | Codes |
|------|-------|
| local auth | `invalid_credentials`, `local_auth_disabled`, `invalid_username`, `password_too_short`, `username_taken`, `too_many_attempts` (429 + `Retry-After`), `account_disabled`, `internal_error` |
| session | `unauthenticated`, `internal_error` |
| account | `current_password_required`, `invalid_current_password`, `confirmation_mismatch`, `owned_rooms` (+ `rooms`), `invalid_display_name` |
| admin | `unauthenticated`, `forbidden`, `invalid_site_role`, `user_not_found`, `self_action_forbidden`, `internal_error` |
| OIDC flow | `oidc_disabled`, `oidc_provider_error`, `invalid_request`, `invalid_state`, `session_changed`, `identity_already_linked`, `unknown_provider`, `identity_not_linked`, `last_login_method`, `internal_error` |
| OIDC provider | `oidc_misconfigured`, `oidc_client_error`, `oidc_unavailable`, `oidc_exchange_failed`, `oidc_missing_id_token`, `oidc_invalid_token` |
| rooms | `room_not_found`, `forbidden`, `unauthorized`, `confirm_mismatch`, `invalid_payload`, `slug_taken`, `slug_invalid`, `target_not_in_room`, `cannot_change_owner`, `cannot_kick_self` |
| playlist | `invalid_payload`, `room_not_found`, `item_not_found`, `preview_not_found`, `playlist_limit`, `playlist_preview_required`, `ssrf_blocked`, `unauthorized` |
| media proxy | `Proxy token expired`, `store_unavailable`, `Forbidden upstream`, `Forbidden redirect`, `Failed to fetch upstream media`, `upstream_expired`, `proxy_body_invalid` |
| local range / HLS | `invalid_capability`, `connect_info_missing`, `not_found`, `not_ready`, `owner_offline`, `range_not_satisfiable`, `provider_timeout`, `provider_error`, `store_unavailable`, `variant_not_found` |
| governor | `too_many_requests`, `rate_limit_key_unavailable`, status-derived codes for key errors (`bad_request`) |
| fallback / normalization | status-derived codes (`not_found`, `method_not_allowed`, `bad_request`, `unprocessable_entity`, …) |

The media-proxy codes are the `ProxyError.message` values and keep their original spelling
(capitals and spaces). `problem_type` percent-encodes the spaces, so the wire `type` is for
example `bakawatch:problem:Proxy%20token%20expired`; `web/src/api/http/problem.ts` compares
full `type` strings and decodes the code, so those values are not part of the snake_case set
the web branches on.

## Origin guard

`crates/api/src/routes/origin_guard.rs`:

- active only when `PUBLIC_DOMAIN` resolves to an origin (`expected_origin`); a schemeless
  value becomes `https://<host>`;
- checks `POST`, `PUT`, `PATCH`, `DELETE` only;
- `Origin` first, then `Referer`; both absent → allowed (curl, CLI);
- exempt paths `/api/ws` and anything under `/api/otlp/`;
- mismatch → `403` `forbidden` with detail "cross-origin request rejected".

## Rate limits

Quota constants live in `crates/ratelimit/src/http.rs`; the named layers and the problem
mapping live in `crates/api/src/ratelimit_layers.rs`. Layers are `tower-governor` keyed
buckets; keys come from `crates/ratelimit/src/keys.rs` (`ClientIpExtractor`,
`ProxyTokenExtractor`, `SessionUserExtractor`, and the HLS/range viewer extractor in
`crates/api/src/routes/local_gate.rs`). The IP key is `ClientIpExtractor::resolve`: the socket peer address,
or the leftmost `X-Forwarded-For` entry when the peer is inside `[api] trusted_proxies`
(default empty: no proxy trusted, the header ignored). The extractor is built once from
config in `build_api_router` (and in `main` for the OTLP route) and handed to the constructors.
The same resolver serves the login throttle and the local-media gate. The proxy token key is the last non-empty path segment.

| Layer | Key | Sustained | Burst | Applied to | 429 counted as |
|-------|-----|-----------|-------|------------|----------------|
| `proxy_ip_limit` | client IP | 2400/min | 2400 | `GET`/`HEAD /api/media/proxy/{token}`, `GET`/`HEAD /api/media/local/{id}`, both HLS routes | `proxy_ip` |
| `proxy_token_limit` | `{token}` path value | 1200/min | 1200 | `GET`/`HEAD /api/media/proxy/{token}` | `proxy_token` |
| viewer limit (`keyed_limit_nonzero`) | `uid` query value | 1200/min | 1200 | `GET`/`HEAD /api/media/local/{id}`, both HLS routes | not counted |
| `media_check_limit` | client IP | 10/min | 10 | `POST /api/media/check` | `media_check` |
| `otlp_ip_limit` | client IP | 120/min | 120 | both OTLP POST paths | not counted |
| `playlist_preview_limit` | session user | 30/min | 30 | no route | `playlist_preview` (always zero) |

A key that cannot be extracted is denied: a missing peer address becomes
`500 rate_limit_key_unavailable`, and the viewer extractor's missing/blank `uid` becomes
`400 bad_request` (the `GovernorError::Other` path in `governor_problem`). Both are
fail-closed by construction (`keyed_limit_nonzero` exits the process if a quota cannot be
built).

Login throttling is not a layer: `crates/auth/src/throttle.rs` reads and records
`auth:fail:ip:{ip}` and `auth:fail:user:{lowercase name}` counters with a fixed 900-second
window, at most 10 failures per IP and 5 per username (`bakawatch_store::throttle`). The
counter is consulted before any account lookup and a store error denies.

`/api/health` reports the four 429 counters (`rateLimit.limits.{proxy_ip,proxy_token,
media_check,playlist_preview}.rejected`), fed by `RejectionCounter` middleware that sits
outside each governor.

## Response conventions

- JSON bodies are `application/json`; problems are `application/problem+json`; the OpenAPI
  documents are `application/yaml`; thumbnails are `image/jpeg`; HLS playlists are
  `application/vnd.apple.mpegurl`; byte ranges and proxied media pass the upstream content
  type (or `application/octet-stream`).
- `HEAD` handlers (`/api/media/proxy/{token}`, `/api/media/local/{id}`) return the same
  status and headers with an empty body; handler-level failures are bare statuses.
- `204` is used by `POST /api/account/password` and `DELETE /api/rooms/{id}`; `201` by
  register and the two playlist-add routes.
- The local range and HLS handlers set `content-length` themselves; the proxy forwards the
  upstream value when present.

```mermaid
sequenceDiagram
  autonumber
  participant C as Client
  participant S as Server
  participant N as problem normalizer
  participant O as origin guard
  participant SL as session layer
  participant H as Handler
  C->>S: POST /api/rooms/x/playlist/items
  S->>N: request
  N->>O: request
  O->>O: Origin vs PUBLIC_DOMAIN
  O->>SL: allowed
  SL->>SL: load bakawatch_session
  SL->>H: request + Session
  H-->>N: 403 problem
  N-->>C: 403 application/problem+json
```
