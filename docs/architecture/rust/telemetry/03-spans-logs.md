# Spans and the event-to-log bridge

Modules: `crates/telemetry/src/http_span.rs`, `ws_span.rs`, `log_bridge.rs`.

| Module | Dependencies |
| --- | --- |
| `http_span.rs` | `axum::{extract::{MatchedPath, Request}, middleware::Next, response::Response}`, `tracing` |
| `ws_span.rs` | `tracing` |
| `log_bridge.rs` | `tracing_subscriber::Layer`, `opentelemetry::logs`, `crate::redact` |

## `http_span.rs` — one `http.server` span per request

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `http_span_middleware` | `pub async fn http_span_middleware(req: Request, next: Next) -> Response` | Creates an `info` span `http.server` with `http_method`, `http_route` (the matched route template, or `unknown` — never the raw path), `room` (only for templates that name one) and `http_status`; runs the rest of the stack inside it; records the response status after. | Creates a span; one `record` after the response. |
| `room_slug_for_route` | `pub fn room_slug_for_route(route: &str, path: &str) -> Option<String>` | Only `/api/rooms/{id}` carries a room slug (the last path segment when non-empty). Every other template carries a media id, proxy token, thumbnail key or uid, so `None`. | None. |

The middleware is layered last in `src/main.rs::build_app`, so it covers every
route the binary serves (API, WS upgrade, OTLP, SPA).

## `ws_span.rs` — one `ws.inbound` span per inbound message

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `ws_message_span` | `pub fn ws_message_span(msg_type: &str, room: Option<&str>) -> tracing::Span` | `info_span!("ws.inbound")` with `ws_message_type`, `room` (recorded when known, else left empty for the dispatcher to fill), `ws_outcome` and `ws_nack` empty. Never carries the payload. | Creates a span. |
| `record_nack` | `pub fn record_nack(code: &str)` | Records the `room:error` code on the current span as `ws_nack` (so a refusal is not read as the handler's normal outcome). | Records on the current span. |

Used by `crates/ws` in `transport/frame.rs` (per text/binary frame, nacks) and
`inbound/mod.rs` (`send_values`, dispatch).

## `log_bridge.rs` — `tracing` event → OTel log record

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `OtelLogBridge` | `pub(crate) struct { pub(crate) logger: SdkLogger }` | Layer that emits one OTel log record per `tracing` event. | — |
| `impl<S: Subscriber> Layer<S> for OtelLogBridge` | `fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>)` | Visits the event fields. Body = the redacted `message` field, else the event target. Sets timestamp/observed timestamp, severity number and text (`ERROR`/`WARN`/`INFO`/`DEBUG`/`TRACE`), body, and one attribute per remaining field with `redact(key, value)`. Emits the record (the SDK attaches the active OTel span's trace/span ids, correlating logs with traces). | Emits a log record to the batch exporter. |
| `FieldVisitor` | `#[derive(Default)] struct { fields: Vec<(String, String)> }` (private) | Collects field name/value pairs as strings. | — |
| `impl tracing::field::Visit for FieldVisitor` | `fn record_debug(&mut self, f, v)` / `fn record_str(&mut self, f, v)` | `debug` values are formatted with `{v:?}`; strings are stored as-is. | None. |

```mermaid
flowchart LR
    ev["tracing event"] --> v["FieldVisitor"]
    v --> body["body: redact(message) or target"]
    v --> attrs["attributes: redact(key, value)"]
    body --> rec["log record (severity, timestamp)"]
    attrs --> rec
    rec --> exp["OTLP /v1/logs batch exporter"]
    span["active OTel span"] -.->|"trace/span ids attached on emit"| rec
```
