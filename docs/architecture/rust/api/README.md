# `bakawatch-api` — HTTP layer

Crate path: `crates/api`. Package `bakawatch-api`, version 0.1.0.

The crate owns everything served under `/api` except the WebSocket upgrade, the
OTLP browser proxy and the SPA: the REST handlers, the session cookie layer, the
session store adapter, the problem-details responses, the origin guard, and the
per-route rate-limit layers. It contains no routing decision about the public
surface order — the binary (`src/main.rs`) composes `/api`, `/api/ws`, the OTLP
proxy and the SPA.

The doc comment in `crates/api/src/lib.rs` names `login_throttle` as a module;
no such module exists. The throttle lives in `bakawatch-auth`
(`crates/auth/src/throttle.rs`) and is documented in `../auth/`.

## Files

| File | Contents |
| --- | --- |
| [01-core.md](01-core.md) | `app.rs` (router assembly), `config.rs`, `session.rs`, `ws_config.rs`, `ratelimit_layers.rs` |
| [02-problem-origin.md](02-problem-origin.md) | `routes/http_problem.rs` (RFC 9457 bodies), `routes/origin_guard.rs` (CSRF guard) |
| [03-routes-auth.md](03-routes-auth.md) | `routes/auth.rs`, `me.rs`, `my_rooms.rs`, `account_routes.rs`, `account_display.rs`, `account_delete.rs`, `admin.rs`, `admin_rooms.rs`, `oidc_routes.rs`, `oidc_link.rs` |
| [04-routes-rooms.md](04-routes-rooms.md) | `routes/rooms/*`, `routes/playlist/*`, `routes/playlist_access.rs` |
| [05-routes-media.md](05-routes-media.md) | `routes/health.rs`, `local.rs`, `local_gate.rs`, `local_range.rs`, `local_hls.rs`, `media_check.rs`, `proxy.rs`, `thumbnails.rs`, `otlp.rs` |
| [06-routes.md](06-routes.md) | every HTTP route as a table, plus the router/middleware layering diagram |

## Module map

```mermaid
flowchart TD
    lib["lib.rs"] --> app["app.rs"]
    lib --> config["config.rs"]
    lib --> session["session.rs"]
    lib --> wsconfig["ws_config.rs"]
    lib --> rl["ratelimit_layers.rs"]
    lib --> routes["routes/mod.rs"]
    app --> routes
    app --> rl
    app --> session
    routes --> problem["routes/http_problem.rs"]
    routes --> origin["routes/origin_guard.rs"]
    routes --> health["routes/health.rs"]
    routes --> auth["routes/auth.rs"]
    routes --> account["routes/account_*.rs"]
    routes --> admin["routes/admin*.rs"]
    routes --> oidc["routes/oidc_*.rs"]
    routes --> rooms["routes/rooms/*"]
    routes --> playlist["routes/playlist/*"]
    routes --> media["routes/local*.rs, media_check.rs, proxy.rs"]
    routes --> otlp["routes/otlp.rs"]
```

## Dependencies

From `crates/api/Cargo.toml`: `bakawatch-store`, `bakawatch-egress`,
`bakawatch-media`, `bakawatch-realtime`, `bakawatch-schema`, `bakawatch-auth`,
`bakawatch-telemetry`, `bakawatch-ratelimit`, `axum`, `tokio`, `tracing`,
`serde`, `serde_json`, `http`, `tower_governor`, `tower`, `tower-sessions`,
`time`, `axum-reverse-proxy`, `rustls`, `problemdetails`.

The crate depends on `bakawatch-realtime` for the engine hub, room lifecycle
operations, playlist REST reducers (via `playlist::rest`) and admin room
listing. The WS socket itself is not in this crate.

## Facts worth knowing

- Every non-2xx body under the normalizer is an RFC 9457 problem body
  (`application/problem+json`), produced in `routes/http_problem.rs`.
- The session layer wraps only the nine session-gated router groups in
  `app.rs::auth_group`, not the whole `/api` nest.
- `/api/media/local` always answers `410`; local files are served by the
  provider browser, proxied via `/api/media/local/{id}`.
- `playlist_preview_limit()` (30/min per user) is defined but not installed on
  any route; `grep` finds only its definition.

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| — | — | The crate starts no tasks of its own. Handlers run on axum's per-request tasks; `spawn_blocking` is not used here. |

Related docs: [`../../../../docs/telemetry.md`](../../../../docs/telemetry.md),
[`../../../../docs/data-model.md`](../../../../docs/data-model.md),
[`../../../../docs/configuration.md`](../../../../docs/configuration.md).
