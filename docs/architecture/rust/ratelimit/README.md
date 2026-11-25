# `bakawatch-ratelimit` — HTTP and WS rate limiting

Crate path: `crates/ratelimit`. Package `bakawatch-ratelimit`, version 0.1.0.

The crate holds the generic machinery only: `tower-governor` layer
construction, key types and key extractors, the per-`(room, user)` in-process
GCRA buckets used by the WS router, and the rejection counters feeding
`/api/health`. The denial-to-response mapping stays in `bakawatch-api`, which
passes its handler in (the crate does not depend on the API layer).

## Files

| File | Contents |
| --- | --- |
| [01-http-keys.md](01-http-keys.md) | `lib.rs` (`nonzero`), `http.rs` (layer builders and quota constants), `keys.rs` (key types and extractors) |
| [02-room.md](02-room.md) | `room.rs`: the seven per-`(room, user)` WS buckets |
| [03-metrics.md](03-metrics.md) | `metrics.rs`: rejection counters, the counting middleware, the health snapshot |

## Module map

```mermaid
flowchart TD
    lib["lib.rs (nonzero)"] --> http["http.rs"]
    lib --> room["room.rs"]
    http --> keys["keys.rs"]
    api["bakawatch-api::ratelimit_layers"] --> http
    api --> keys
    api --> metrics["metrics.rs"]
    ws["bakawatch-realtime::dispatch::router"] --> room
    ws --> metrics
    health["bakawatch-api::routes::health"] --> metrics
```

## Dependencies

From `crates/ratelimit/Cargo.toml`: `bakawatch-schema` (the `RateLimitSnapshot`
body and `MessageKind`), `governor`, `tower_governor`, `axum`, `http`, `ipnet`,
`serde_json`, `tracing`.

## Limits at a glance

HTTP (installed by `bakawatch-api::ratelimit_layers`):

| Name | Route | Sustained | Burst | Key |
| --- | --- | --- | --- | --- |
| proxy per IP | `GET/HEAD /api/media/proxy/{token}` | 2400/min | 2400 | client IP |
| proxy per token | same route | 1200/min | 1200 | path token |
| media check | `POST /api/media/check` | 10/min | 10 | client IP |
| OTLP proxy | `POST /api/otlp/v1/*` | 120/min | 120 | client IP |
| playlist preview | not installed on any route | 30/min | 30 | session cookie value |

WS (in-process, per `(room, user)`):

| Bucket | Cells | Refill | Sustained | Cost per message |
| --- | --- | --- | --- | --- |
| `seek:preview` | 480 | 50 ms | 20/s | 1 |
| `playback:seek` | 600 | 10 ms | 100/s | 1 |
| `playback:play` / `playback:pause` (shared) | 20 | 250 ms | 4/s | 1 |
| `participant:update` | 30 | 500 ms | 2/s | 1 |
| `cursor:point` | 60 | 50 ms | 20/s | 1 |
| `webrtc:signal` | 60 | 333 ms | 3/s | 4 |
| `playlist:preview` | 30 | 2 s | 0.5/s | 1 |

Fail-closed rules: an HTTP request whose key cannot be extracted is denied; a WS
bucket error (`check_key_n` failure) denies; the layer builders refuse to run
unlimited (they exit the process on an impossible zero quota rather than install
no limit).

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| — | — | None. The crate starts no tasks; buckets are in-process and swept by the realtime hub's ticker (`RoomLimits::retain_recent` is called from there). |
