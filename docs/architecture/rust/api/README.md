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
| [02-problem-origin.md](02-problem-origin.md) | `routes/transport/problem.rs` (RFC 9457 bodies), `routes/transport/origin_guard.rs` (CSRF guard) |
| [03-routes-auth.md](03-routes-auth.md) | `routes/auth/mod.rs`, `account/me.rs`, `rooms/my_rooms.rs`, `account/mod.rs`, `account/display.rs`, `account/delete.rs`, `admin.rs`, `admin/rooms.rs`, `auth/oidc.rs`, `auth/oidc_link.rs` |
| [04-routes-rooms.md](04-routes-rooms.md) | `routes/rooms/*`, `routes/rooms/playlist/*`, `routes/rooms/playlist/access.rs` |
| [05-routes-media.md](05-routes-media.md) | `routes/transport/health.rs`, `local.rs`, `local/gate.rs`, `local/range.rs`, `media/check.rs`, `media/proxy.rs`, `media/thumbnails.rs`, `transport/otlp.rs` |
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
    routes --> problem["routes/transport/problem.rs"]
    routes --> origin["routes/transport/origin_guard.rs"]
    routes --> health["routes/transport/health.rs"]
    routes --> auth["routes/auth/mod.rs"]
    routes --> account["routes/account/*"]
    routes --> admin["routes/admin/*"]
    routes --> oidc["routes/auth/*"]
    routes --> rooms["routes/rooms/*"]
    routes --> playlist["routes/rooms/playlist/*"]
    routes --> media["routes/local/*, routes/media/*"]
    routes --> otlp["routes/transport/otlp.rs"]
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
  (`application/problem+json`), produced in `routes/transport/problem.rs`.
- The session layer wraps only the nine session-gated router groups in
  `app.rs::auth_group`, not the whole `/api` nest.
- `/api/media/local` always answers `410`; local files are served by the
  provider browser, proxied via `/api/media/local/{id}`.

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| — | — | The crate starts no tasks of its own. Handlers run on axum's per-request tasks; `spawn_blocking` is not used here. |

Related docs: [`../../../../docs/telemetry.md`](../../../../docs/telemetry.md),
[`../../../../docs/data-model.md`](../../../../docs/data-model.md),
[`../../../../docs/configuration.md`](../../../../docs/configuration.md).
