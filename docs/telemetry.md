# Backend telemetry (SYNC-100)

Off by default. Set `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT` to ship traces, logs
and errors to a self-hosted SigNoz stack (or any OTel collector).

## Env vars

| Setting | Env | TOML | Default | Meaning |
| --- | --- | --- | --- | --- |
| `otel_exporter_otlp_endpoint` | `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT` | `[telemetry]` | unset (OFF) | Collector base URL, OTLP over HTTP, e.g. `http://otel-collector:4318` |
| `otel_service_name` | `TELEMETRY__OTEL_SERVICE_NAME` | `[telemetry]` | `bakawatch` | `service.name` resource attribute |
| `log_filter` | `TELEMETRY__LOG_FILTER` | `[telemetry]` | `info` | Log filter (`EnvFilter` syntax), applies to stdout and OTel logs/spans |

`OTEL_RESOURCE_ATTRIBUTES` is read by the OpenTelemetry SDK itself, not by the
layered config, so its name is unchanged. Set the deployment environment with
it, for example `OTEL_RESOURCE_ATTRIBUTES=deployment.environment=production`.

## Log levels

`TELEMETRY__LOG_FILTER` (formerly `BAKAWATCH_LOG`) accepts any
`EnvFilter` directive. The default `info`
keeps startup, auth outcomes, room joins/deletes, and warnings. Verbose
backend tracing (decision points: WS dispatch outcomes, admission,
playback/playlist revisions, CAS retries, rate-limit denials, media
resolve/fetch, session lifecycle):

- `info,bakawatch=debug` — decision points, no payloads or secrets.
- `info,bakawatch=trace` — also per-frame relay chunks and clock ticks
  (very noisy, off by default).

Every telemetry field passes through `redact` (below): usernames hash to
`user:<sha256-8>`, room ids ship as the raw petname slug (the slug is also
the room's join link, so hashing it adds no privacy; item ids are not slugs
and stay hashed client-side), media URLs collapse to `host`, tokens and
passwords become `[REDACTED]`.

Telemetry is OFF when the endpoint is unset or blank: no exporter is
installed, no span/log pipeline runs, startup never panics and opens no
outbound telemetry connection. Flags mirror the env names:
`--otel-exporter-otlp-endpoint`, `--otel-service-name`.

## Endpoints

| Signal | Backend export | Browser proxy |
| ------ | -------------- | ------------- |
| Traces | `POST {endpoint}/v1/traces` | `POST /api/otlp/v1/traces` |
| Logs | `POST {endpoint}/v1/logs` | `POST /api/otlp/v1/logs` |

Transport is OTLP/HTTP with **protobuf** encoding, batch-exported; the
batch pipelines flush on graceful shutdown. Browser proxy details:

- Same-origin only; only the two paths above are forwarded (exact prefixes,
  no path parameters, no traversal).
- Request body and `content-type` are forwarded unchanged.
- Bodies are capped at 256 KiB (larger → `413`).
- Per-IP rate limit: 120/min (`otlp_ip_limit`); over → `429`.
- When the endpoint is unset the proxy routes do not exist (404).

HTTP spans carry method, route template, the room slug on the one route that
names one (`DELETE /api/rooms/{id}`), and status only. WS spans carry the
inbound message type and the room slug only. Log records carry `trace_id`/`span_id`
when emitted inside a span. SigNoz also surfaces errors from span events
and exception logs. Browser telemetry is sent through the `/api/otlp`
proxy below.

## What is redacted

`bakawatch_telemetry::redact::redact(key, value)` guards every span field and every log
attribute sent to the collector:

- `userSecret`, `joinPassword`, `password`, tokens, proxy tokens, session
  and cookie values, viewer capabilities → `[REDACTED]`.
- Media proxy path segments (`/api/media/proxy/<token>/…`) → token
  replaced with `[REDACTED]`.
- Full media URLs → `scheme://host[:port]` only.
- Email addresses (any field) → `[REDACTED_EMAIL]`.
- Usernames and user ids → `user:<sha256-8>` pseudonym.
- Room ids → the raw petname slug. The slug is also the room's join link,
  so it is not hashed; the browser sends the same slug as `room.id`.

## Minimal OpenTelemetry Collector config (exports to SigNoz)

OTLP receiver on 4318; traces, logs and errors forwarded over OTLP to the
self-hosted SigNoz OTel collector endpoint (replace the placeholder):

```yaml
receivers:
  otlp:
    protocols:
      http:
        endpoint: 0.0.0.0:4318
exporters:
  otlp/signoz:
    endpoint: https://<signoz-otel-collector-host>:4317
    tls: { insecure: false }
service:
  pipelines:
    traces: { receivers: [otlp], exporters: [otlp/signoz] }
    logs: { receivers: [otlp], exporters: [otlp/signoz] }
```
