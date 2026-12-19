# `bakawatch-telemetry` — Sentry setup, spans, redaction

Crate path: `crates/telemetry`. Package `bakawatch-telemetry`, version `0.0.0`.

Telemetry is OFF by default: with `TELEMETRY__SENTRY_DSN` unset or blank,
`TelemetryConfig::init` installs only the fmt subscriber and returns `None` — no
Sentry client, no network. With a DSN, the Sentry SDK sends `tracing` spans as
transactions, events as structured logs, `ERROR` events as issues, and panics. A
DSN that does not parse is logged as a warning and treated as OFF.

The crate never reads the environment for settings; the root loader builds
`TelemetryArgs` and hands `TelemetryConfig` to `init`. The one exception is
`BAKAWATCH_GIT_SHA`, read at runtime by `init::release` for the Sentry release.

The browser has its own Sentry project and DSN. The page receives the DSN, and the
tunnel path, from `GET /api/telemetry` (`crates/api/src/routes/transport/telemetry.rs`).
The browser never contacts Sentry directly (content blockers drop those requests): it
posts its envelopes to the backend tunnel, which forwards only envelopes addressed to the
browser DSN ([04-tunnel.md](04-tunnel.md)).

## Files

| File | Contents |
| --- | --- |
| [01-init-config.md](01-init-config.md) | `config.rs` (`TelemetryArgs`), `init.rs` (subscriber, Sentry client, guard) |
| [02-redact.md](02-redact.md) | `redact.rs` (one redaction helper), `scrub.rs` (SDK `before_send` hooks) |
| [03-spans-logs.md](03-spans-logs.md) | `http_span.rs` (`http.server` middleware), `ws_span.rs` (`ws.inbound`) |
| [04-tunnel.md](04-tunnel.md) | `tunnel.rs` (`TunnelTarget`: envelope check, upstream URL and auth for the browser tunnel) |

## Module map

```mermaid
flowchart TD
    lib["lib.rs"] --> config["config.rs"]
    lib --> init["init.rs"]
    lib --> http["http_span.rs"]
    lib --> ws["ws_span.rs"]
    lib --> redact["redact.rs"]
    lib --> scrub["scrub.rs"]
    lib --> tunnel["tunnel.rs"]
    config --> init
    init --> scrub
    scrub --> redact
```

## `lib.rs`

Module declarations only: `config`, `http_span`, `init`, `redact`, `scrub`,
`tunnel`, `ws_span`. No items. The module doc describes the behaviour above (OFF without a
DSN, `TELEMETRY__LOG_FILTER` default `info`).

## Dependencies

From `crates/telemetry/Cargo.toml`: `sha2`, `url`, `axum`, `tracing`, `serde`,
`serde_json`, `tracing-subscriber`, `sentry` (with its tracing integration: `SpanLayer`,
`LogLayer`, `ErrorLayer`), `rustls`. Dev-dependencies: `criterion`, `serde_json`
(bench `redact`).

## Behaviour summary

- `init` always installs a `tracing_subscriber` registry with an `EnvFilter` from
  the log directive (default `info`; a syntax error falls back to `info`) and the
  fmt layer, so stdout logging does not depend on the Sentry config.
- With a valid DSN the same subscriber also gets `SpanLayer` (spans become
  transactions), `LogLayer` (events become structured logs) and `ErrorLayer`
  (`ERROR` events become issues). The SDK client is created with the release,
  environment, traces sample rate and the two `before_send` hooks from `scrub.rs`.
- `TelemetryGuard` holds the SDK's `ClientInitGuard`. Dropping it closes the
  Sentry client; `main` drops it after the server has drained.
- `redact()` is the one redaction helper call sites use for span fields and log
  attributes. Room slugs pass through raw, user ids and usernames become
  `user:<sha256-8>`, secrets become `[REDACTED]`, emails `[REDACTED_EMAIL]`, and
  media URLs collapse to `scheme://host[:port]`.

Related existing doc: [`../../../../docs/telemetry.md`](../../../../docs/telemetry.md).

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| — | — | The crate spawns no task itself. When a DSN is set, the Sentry SDK runs its own background transport and log batching threads, created inside `sentry::init`. |
