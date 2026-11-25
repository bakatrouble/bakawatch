# API routes and middleware layering

Every path is under the `/api` nest built in `crates/api/src/app.rs`; the WS
route and the SPA are merged by the binary (`src/main.rs::build_app`). Types in
the request/response columns are `bakawatch_schema::http` items unless stated;
handler paths in the table are relative to `crates/api/src/` unless they name
another crate.

## Route table

| # | Method | Path | Handler (`file::fn`) | Auth requirement | Rate limit | Request | Response |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | GET | `/api/health` | `routes/health.rs::health` | none | none | — | `HealthResponse` (200, or 503 when Valkey is down) |
| 2 | GET | `/api/ready` | `routes/health.rs::ready` | none | none | — | `ReadyResponse` (200, or 503 draining / Valkey down) |
| 3 | GET | `/api/openapi.yaml` | `src/openapi.rs::openapi_yaml` | none | none | — | embedded OpenAPI YAML (`application/yaml`) |
| 4 | GET | `/api/asyncapi.yaml` | `src/openapi.rs::asyncapi_yaml` | none | none | — | embedded AsyncAPI YAML |
| 5 | GET, HEAD | `/api/media/proxy/{token}` | `crates/media/src/proxy/routes.rs::handler` (built by `routes/proxy.rs`) | none; the token is the capability | per-IP 2400/min + per-token 1200/min | `Range` header optional | upstream media bytes (200/206) or problem |
| 6 | GET | `/api/thumbnails/{key}` | `routes/thumbnails.rs::serve_thumbnail` | none (key = `sha256(source_url)` hex, must be cached) | none | — | `image/jpeg` with long immutable cache header, or 404 |
| 7 | POST | `/api/media/local` | `routes/local.rs::local_upload_disabled` | none | none | — | always `410` `upload-disabled` |
| 8 | POST | `/api/media/check` | `routes/media_check.rs::check_handler` | none | 10/min per IP | `MediaCheckBody {url}` | `CheckSuccess` or `CheckFailure` (200); 400 `invalid_url`/`invalid_json`; 429 |
| 9 | GET, HEAD | `/api/media/local/{id}` | `routes/local_range.rs::local_range_handler` | viewer capability `vt`+`uid` (query), IP-bound; no session | per-viewer `uid` 1200/min + per-IP 2400/min | `LocalQuery {vt, uid}`, `Range` header | bytes (200 full / 206 partial / 416), 403, 404, 410 provider offline, 429, 502, 504 |
| 10 | GET | `/api/media/local/{id}/hls` | `routes/local_hls.rs::master_handler` | viewer capability `vt`+`uid` | per-viewer 1200/min + per-IP 2400/min | `HlsQuery {vt, uid}` | `application/vnd.apple.mpegurl`, `private, max-age=5` |
| 11 | GET | `/api/media/local/{id}/hls/{variantId}` | `routes/local_hls.rs::variant_handler` | viewer capability `vt`+`uid` | per-viewer 1200/min + per-IP 2400/min | `HlsQuery` | variant playlist; 404 `variant_not_found` / `not_ready` |
| 12 | POST | `/api/auth/register` | `routes/auth.rs::register` | none | none | `Credentials {username, password}` | `AuthUser` (201); 400, 403, 409, 500 |
| 13 | POST | `/api/auth/login` | `routes/auth.rs::login` | none; store-backed throttle by IP + username | none (throttle is a handler call, not a layer) | `Credentials` | `AuthUser` (200); 401 uniform, 403, 429 + `Retry-After`, 500 |
| 14 | POST | `/api/auth/logout` | `routes/auth.rs::logout` | session (optional; always succeeds while local auth is on) | none | — | `LogoutResponse`; 403 when local auth is off, 500 |
| 15 | GET | `/api/auth/policy` | `routes/auth.rs::policy` | none | none | — | `AuthPolicy {passwordMinLength}` |
| 16 | GET | `/api/me` | `routes/me.rs::me` | session optional (anonymous gets `user: null`) | none | — | `MeResponse`; 500 |
| 17 | GET | `/api/me/rooms` | `routes/my_rooms.rs::list_my_rooms` | session required | none | — | `{"rooms": [MyRoomRow]}`; 401, 500 |
| 18 | POST | `/api/account/password` | `routes/account_routes.rs::change_password` | session required | none | `PasswordRequest {currentPassword?, newPassword}` | `204`; 400, 401, 403, 500 |
| 19 | POST | `/api/account/display-name` | `routes/account_display.rs::set_display_name` | session required | none | `DisplayNameBody {displayName?}` | `DisplayNameBody`; 400, 401, 500 |
| 20 | DELETE | `/api/account` | `routes/account_delete.rs::delete_account` | session required | none | optional `DeleteAccountRequest {currentPassword?, typedUsername?}` | `DeleteAccountResponse`; 400 (incl. `owned_rooms` + `rooms`), 401, 403, 500 |
| 21 | GET | `/api/admin/users` | `routes/admin.rs::list_users` | admin session | none | `ListQuery {limit, offset}` | `[AdminUserRow]`; 401, 403, 500 |
| 22 | PATCH | `/api/admin/users/{uid}` | `routes/admin.rs::patch_user` | admin session | none | `PatchUser {siteRole?, disabled?}` | `AdminUserRow`; 400, 401, 403, 404, 500 |
| 23 | GET | `/api/admin/rooms` | `routes/admin_rooms.rs::list_rooms` | admin session | none | `ListQuery` | `{"rooms": [AdminRoomRow], "total"}`; 401, 403, 500 |
| 24 | GET | `/api/auth/oidc/login` | `routes/oidc_routes.rs::login` | none | none | — | `302` + `Location`; 404 disabled, 500, 502 |
| 25 | GET | `/api/auth/oidc/callback` | `routes/oidc_routes.rs::callback` | none (validates `state` against the session) | none | `CallbackQuery {code?, state?, error?}` | `AuthUser` (login or link); 400, 401, 403, 404, 409, 500, 502 |
| 26 | GET | `/api/auth/oidc/link` | `routes/oidc_link.rs::link` | session required | none | — | `302` + `Location`; 401, 404, 500, 502 |
| 27 | DELETE | `/api/auth/oidc/link` | `routes/oidc_link.rs::unlink` | session required | none | `ProviderSelect {provider?}` (query or body) | `UnlinkResponse`; 400 `last_login_method`, 401, 404, 500 |
| 28 | DELETE | `/api/rooms/{id}` | `routes/rooms/mod.rs::delete_room_handler` | owner (session or anonymous `userId`+`userSecret`) or site admin; `confirm` must equal the slug | none | `DeleteRequest {confirm, identity}` | `204`; 400 `confirm_mismatch`, 403, 404, 500 |
| 29 | PATCH | `/api/rooms/{id}/settings` | `routes/rooms/settings.rs::patch_room_settings` | field-dependent: owner (password, default role, slug), owner+moderator (display name), owner+site admin (YouTube IFrame); anonymous owner pair accepted | none | `RoomSettingsPatch` (all optional) | `RoomSnapshotPayload`; 400, 403, 404, 409 `slug_taken`, 500 |
| 30 | PUT | `/api/rooms/{id}/participants/{userId}/role` | `routes/rooms/role.rs::update_participant_role` | owner only | none | `ParticipantRoleRequest {role, identity}` | `RoomSnapshotPayload`; 400, 403, 404, 500 |
| 31 | POST | `/api/rooms/{id}/participants/{userId}/kick` | `routes/rooms/kick.rs::kick_participant` | owner (anyone but self) or moderator (guests only) | none | `ParticipantKickRequest {identity?}` (may be empty) | `RoomSnapshotPayload`; 400, 403, 404, 500 |
| 32 | POST | `/api/rooms/{id}/playlist/items` | `routes/playlist/add.rs::add_url_handler` | owner-or-moderator via `playlist::rest` gate (session or anonymous pair) | none | `AddUrlRequest {url, name?, identity}` | `PlaylistItem` (201); 400 `invalid_payload`/`ssrf_blocked`, 403, 404, 409, 500 |
| 33 | POST | `/api/rooms/{id}/playlist/items/local` | `routes/playlist/add.rs::add_local_handler` | same gate | none | `AddLocalRequest` | `PlaylistItem` (201); 400, 403, 404, 409, 500 |
| 34 | PATCH | `/api/rooms/{id}/playlist/items/{itemId}` | `routes/playlist/edit.rs::rename_handler` | same gate | none | `RenameRequest` | `PlaylistStateResponse`; 400, 403, 404, 500 |
| 35 | DELETE | `/api/rooms/{id}/playlist/items/{itemId}` | `routes/playlist/edit.rs::remove_handler` | same gate | none | `PlaylistAuthBody` | `PlaylistStateResponse`; 400, 403, 404, 500 |
| 36 | POST | `/api/rooms/{id}/playlist/items/{itemId}/retry` | `routes/playlist/edit.rs::retry_handler` | same gate | none | `PlaylistAuthBody` | `PlaylistStateResponse`; 400, 403, 404, 500 |
| 37 | POST | `/api/rooms/{id}/playlist/items/{itemId}/move` | `routes/playlist/edit.rs::move_handler` | same gate | none | `MoveRequest {toIndex, identity}` | `PlaylistStateResponse`; 400, 403, 404, 500 |
| 38 | POST | `/api/rooms/{id}/playlist/import` | `routes/playlist/import.rs::import_handler` | same gate | none | `ImportRequest {previewId, entryIds, identity}` | `ImportResponse {outcome}`; 400, 403, 404, 500 |
| 39 | POST | `/api/otlp/v1/traces` | reverse proxy (`routes/otlp.rs::build_router`) | none | 120/min per IP | OTLP/HTTP protobuf, body ≤ 256 KiB | collector response; 413 over the cap |
| 40 | POST | `/api/otlp/v1/logs` | reverse proxy (`routes/otlp.rs::build_router`) | none | 120/min per IP | OTLP/HTTP protobuf, body ≤ 256 KiB | collector response; 413 |
| 41 | GET | `/api/ws` | `crates/ws/src/transport/mod.rs::ws_handler` (route built in `crates/ws/src/lib.rs::router`) | session optional (anonymous allowed); per-message WS buckets | in-process per-`(room,user)` GCRA buckets per message kind | WebSocket upgrade | `101`; `503` while draining |
| 42 | GET | any non-`/api` path | `src/web.rs::spa_router` | none | none | — | embedded SPA (release) or Vite proxy (debug) |

Notes:

- Row 5's per-IP/per-token numbers come from `crates/ratelimit/src/http.rs`
  (`PROXY_IP_PER_MINUTE = 2400`, `PROXY_TOKEN_PER_MINUTE = 1200`). Comments in
  `crates/ratelimit/src/metrics.rs` say 240/min and 120/min; the constants are
  what the layer installs.
- `playlist_preview_limit()` (30/min per user) is not installed on any REST
  route. The equivalent per-`(room,user)` limit runs on the WS
  `playlist:preview` message (`crates/ratelimit/src/room.rs`).
- Unknown `/api/*` paths answer the nest fallback: a `404` problem body.
- Routes 3 and 4 are the `docs` router the binary passes into
  `build_api_router` (`src/openapi.rs::router`).

## Middleware layering

Layer order, outermost first (axum: the last `.layer` added is outermost):

```mermaid
flowchart TB
    req["request"] --> span["http.server span (src/main.rs, outermost)"]
    span --> spa{"path under /api?"}
    spa -- no --> spaRouter["SPA router: embedded bundle or Vite proxy"]
    spa -- yes --> pick{"exact /api/otlp/v1/traces or /logs?"}
    pick -- yes --> otlp["OTLP reverse proxy: per-IP limit + 256 KiB cap"]
    pick -- no --> norm["problem normalizer (with_problem_layer)"]
    norm --> guard["origin guard (POST/PUT/PATCH/DELETE)"]
    guard --> nest["/api nest (own 404 fallback)"]
    nest --> open["open: health, ready, docs, proxy, thumbnails, local upload, media check, local range, HLS"]
    nest --> sess["session layer (bakawatch_session cookie)"]
    sess --> gated["nine gated groups: auth, me, my_rooms, account, oidc, rooms, playlist, admin, admin_rooms"]
    nest --> ws["/api/ws upgrade (session layer applied separately in main.rs)"]
    open --> rl1["route governors where installed: proxy, media check, local range/HLS"]
    gated --> handlers["handlers"]
    ws --> wsh["socket loop (ws crate)"]
```

Per-router governor order:

```mermaid
flowchart LR
    a["request"] --> b["count_rejections (PROXY_IP)"] --> c["per-IP governor 2400/min"] --> d["count_rejections (PROXY_TOKEN)"] --> e["per-token governor 1200/min"] --> f["proxy handler"]
```

Local range/HLS: request → per-IP governor (2400/min) → per-viewer governor
(1200/min, key `uid`) → handler. Media check: request → rejection counter →
10/min per-IP governor → handler. OTLP: request → per-IP governor (120/min) →
body cap → reverse proxy.

Factual discrepancy: `routes/http_problem.rs` says to apply
`with_problem_layer` "outermost, after the SPA and OTLP merges, so it covers
every route the binary serves", while `src/main.rs` calls `surface` (which
includes the normalizer) before merging the OTLP router and the SPA. In the
code as written the normalizer covers `/api` routes and `/api/ws` only.
