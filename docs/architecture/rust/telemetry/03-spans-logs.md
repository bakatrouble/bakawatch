# Spans and the Sentry span and log layers

Modules: `crates/telemetry/src/http_span.rs`, `ws_span.rs`.

Events become Sentry logs and `ERROR` events become issues through the SDK's
tracing integration (`LogLayer`, `ErrorLayer`), added in `init.rs`. This crate
defines no event-to-log bridge of its own.

| Module | Dependencies |
| --- | --- |
| `http_span.rs` | `axum::{extract::{MatchedPath, Request}, middleware::Next, response::Response}`, `tracing` |
| `ws_span.rs` | `tracing` |

## `http_span.rs` — one `http.server` span per request

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `http_span_middleware` | `pub async fn http_span_middleware(req: Request, next: Next) -> Response` | Creates an `info` span `http.server` with `sentry.name` (`{METHOD} {route template}`), `sentry.op` (`http.server`), `sentry.trace` (the request's `sentry-trace` header, when present, so the transaction continues the browser trace), `http_method`, `http_route` (the matched route template, or `unknown` — never the raw path), `room` (only for templates that name one) and `http_status`; runs the rest of the stack inside it; records the response status after. | Creates a span; one `record` after the response. |
| `room_slug_for_route` | `pub fn room_slug_for_route(route: &str, path: &str) -> Option<String>` | Only `/api/rooms/{id}` carries a room slug (the last path segment when non-empty). Every other template carries a media id, proxy token, thumbnail key or uid, so `None`. | None. |

The middleware is layered last in `src/app.rs::build_app`, so it is the outermost
layer and covers every route the binary serves (API, WS upgrade, SPA).

## `ws_span.rs` — one `ws.inbound` span per inbound message

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ws_message_span` | `pub fn ws_message_span(msg_type: &str, room: Option<&str>) -> tracing::Span` | `info_span!("ws.inbound")` with `sentry.name` (`ws {msg_type}`), `sentry.op` (`ws.server`), `ws_message_type`, `room` (recorded when known, else left empty for the dispatcher to fill), `ws_outcome` and `ws_nack` empty. Never carries the payload. | Creates a span. |
| `record_nack` | `pub fn record_nack(code: &str)` | Records the `room:error` code on the current span as `ws_nack` (so a refusal is not read as the handler's normal outcome). | Records on the current span. |

Used by `crates/ws` in `transport/frame.rs` (per text/binary frame, nacks) and
`inbound/mod.rs` (`send_values`, dispatch).

## Redaction of span fields

Span fields are not passed through the SDK hook (transactions have none), so the
values are redacted where they are recorded: the room slug in `http_span` and
`ws_span` is the raw slug (rooms are not secret, see
[02-redact.md](02-redact.md)); user ids and other identifiers recorded by other
crates go through `redact()` at the call site.

## Log and error text

Structured logs pass `scrub_log` and error events pass `scrub_event`
([02-redact.md](02-redact.md)). The `TELEMETRY__LOG_FILTER` directive (default
`info`) is one filter in front of the stdout, Sentry log and error layers, so an
event it drops reaches none of them.

```mermaid
flowchart LR
    ev["tracing event"] --> filt{"log filter"}
    filt -- "dropped" --> none["stdout only"]
    filt -- "kept" --> fmt["fmt layer (stdout)"]
    filt -- "kept" --> logs["LogLayer"]
    logs --> scrubL["scrub_log"]
    scrubL --> sdk["Sentry client (batched)"]
    ev -- "ERROR" --> err["ErrorLayer"]
    err --> scrubE["scrub_event"]
    scrubE --> sdk
    span["http.server / ws.inbound span"] --> tx["SpanLayer: transaction"]
    tx --> sdk
```
