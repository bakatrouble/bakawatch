# `bakawatch-telemetry` — OTLP export, spans, redaction

Crate path: `crates/telemetry`. Package `bakawatch-telemetry`, version 0.1.0.

Telemetry is OFF by default: with `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT`
unset or blank, `init::init` installs only the fmt subscriber and returns
`None` — no exporter, no network, no panic. When set, a span layer and a
`tracing`-event → OTel-log bridge export OTLP/HTTP protobuf to `{base}/v1/*`.

The crate never reads the environment for settings (only `otlp_headers` reads
`OTEL_EXPORTER_OTLP_*HEADERS`, which the OTel spec reserves for the exporter
itself); the root loader builds `TelemetryConfig`.

## Files

| File | Contents |
| --- | --- |
| [01-init-config.md](01-init-config.md) | `config.rs` (`TelemetryArgs`), `init.rs` (subscriber, exporters, guard), `build.rs` (git revision) |
| [02-redact.md](02-redact.md) | `redact.rs` (one redaction helper), `otlp_headers.rs` (collector auth headers for the browser proxy) |
| [03-spans-logs.md](03-spans-logs.md) | `http_span.rs` (`http.server` middleware), `ws_span.rs` (`ws.inbound`), `log_bridge.rs` (event → OTel log) |

## Module map

```mermaid
flowchart TD
    lib["lib.rs"] --> config["config.rs"]
    lib --> init["init.rs"]
    lib --> http["http_span.rs"]
    lib --> bridge["log_bridge.rs"]
    lib --> headers["otlp_headers.rs"]
    lib --> redact["redact.rs"]
    lib --> ws["ws_span.rs"]
    config --> init
    init --> bridge
    bridge --> redact
```

## `lib.rs`

Module declarations only: `config`, `http_span`, `init`, `log_bridge`,
`otlp_headers`, `redact`, `ws_span`. No items.

## Dependencies

From `crates/telemetry/Cargo.toml`: `sha2`, `url`, `axum`, `tracing`,
`serde`, `tracing-subscriber`, `tracing-opentelemetry`, `opentelemetry`,
`opentelemetry_sdk`, `opentelemetry-otlp`. Dev-dependency: `criterion`
(bench `redact`).

## Behaviour summary

- `init` installs `tracing_subscriber::registry()` with an `EnvFilter` from
  `log_directive` (default `info`, syntax errors fall back to `info`) and the
  fmt layer on every path.
- The resource carries `service.name`, `service.version` (`CARGO_PKG_VERSION`)
  and `vcs.ref.head.revision` (`BAKAWATCH_GIT_SHA` from `build.rs`).
- `TelemetryGuard` flushes and shuts down both providers on drop.
- `redact()` is the single copy used by every crate for span fields and log
  attributes; room slugs pass through raw, user ids/usernames become
  `user:<sha256-8>`, secrets become `[REDACTED]`, emails `[REDACTED_EMAIL]`,
  media URLs collapse to `scheme://host[:port]`.

Related existing doc: [`../../../../docs/telemetry.md`](../../../../docs/telemetry.md).

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| — | — | The crate spawns no task itself. When enabled, the `opentelemetry_sdk` batch span and log processors run their own background export threads (created inside `SdkTracerProvider`/`SdkLoggerProvider` in `init::init`). |
