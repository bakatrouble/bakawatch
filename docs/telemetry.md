# Telemetry

Backend and browser report to Sentry, or to a server that speaks the Sentry
protocol (Rustrak). Traces, logs, errors and panics all go through the Sentry
SDKs. There is no OpenTelemetry export and no collector.

Each side is off until its DSN is set, and they use separate projects.

## Settings

| Setting | Env | TOML | Default | Meaning |
| --- | --- | --- | --- | --- |
| `sentry_dsn` | `TELEMETRY__SENTRY_DSN` | `[telemetry]` | unset (OFF) | DSN of the backend project |
| `browser_sentry_dsn` | `TELEMETRY__BROWSER_SENTRY_DSN` | `[telemetry]` | unset (OFF) | DSN of the browser project |
| `environment` | `TELEMETRY__ENVIRONMENT` | `[telemetry]` | `production` | Sentry `environment` tag, backend and browser |
| `traces_sample_rate` | `TELEMETRY__TRACES_SAMPLE_RATE` | `[telemetry]` | `1.0` | Share of transactions sent, 0 to 1 (out of range is clamped) |
| `replays_session_sample_rate` | `TELEMETRY__REPLAYS_SESSION_SAMPLE_RATE` | `[telemetry]` | `0.1` | Share of browser sessions recorded as a session replay, 0 to 1 |
| `replays_on_error_sample_rate` | `TELEMETRY__REPLAYS_ON_ERROR_SAMPLE_RATE` | `[telemetry]` | `1.0` | Share of the other browser sessions whose replay is kept when an error happens, 0 to 1 |
| `log_filter` | `TELEMETRY__LOG_FILTER` | `[telemetry]` | `info` | Log filter (`EnvFilter` syntax), applies to stdout and Sentry |

Flags mirror the setting names: `--sentry-dsn`, `--browser-sentry-dsn`,
`--environment`, `--traces-sample-rate`, `--replays-session-sample-rate`,
`--replays-on-error-sample-rate`, `--log-filter`.

The release is `BAKAWATCH_GIT_SHA` (set by the container image); it is left
off when that is unset. The same value is the browser's release.

A value that is not a DSN disables backend telemetry with a warning; startup
never fails over telemetry and opens no connection while it is off.

## Backend

The Sentry client starts first in `main`, before any log line. Three
`tracing` layers feed it:

- spans (`SpanLayer`): each root span is a transaction, child spans are spans.
  `http.server` is named `<METHOD> <route template>` and continues the browser's
  trace when the request carries a `sentry-trace` header. `ws.inbound` is named
  `ws <message type>`.
- events (`LogLayer`): every event the log filter passes is a structured log,
  tied to its trace.
- errors (`ErrorLayer`): `ERROR` events also become Sentry issues. Panics are
  captured by the SDK.

`TELEMETRY__LOG_FILTER` (formerly `BAKAWATCH_LOG`) accepts any `EnvFilter`
directive. The default `info` keeps startup, auth outcomes, room joins and
deletes, and warnings. Verbose backend tracing (decision points: WS dispatch
outcomes, admission, playback and playlist revisions, CAS retries, rate-limit
denials, media resolve and fetch, session lifecycle):

- `info,bakawatch=debug`: decision points, no payloads or secrets.
- `info,bakawatch=trace`: also per-frame relay chunks and clock ticks (very
  noisy, off by default).

HTTP spans carry method, route template, the room slug on the one route that
names one (`DELETE /api/rooms/{id}`), and status only. WS spans carry the
inbound message type and the room slug only.

## Browser

The page asks the server where to report: `GET /api/telemetry` answers
`{ dsn, tunnel, environment, release, tracesSampleRate, replaysSessionSampleRate, replaysOnErrorSampleRate }`, with `dsn: null` when no
browser DSN is set. The DSN is public by design, so the answer holds no
secret. With `dsn: null`, or in a dev build, the Sentry SDK is never loaded.

Browser telemetry runs in production builds, or in any build when
`VITE_TELEMETRY=1`; `VITE_TELEMETRY_LEVEL=debug` also ships debug-level
events (sync decisions, seek-preview transitions, presence and preference
cadence).

The browser posts everything to a same-origin tunnel, `POST /api/otlp/v1/traces`,
and the server forwards it to the browser project. Content blockers drop
requests to Sentry servers, so a direct request would never arrive. The tunnel
exists only when a browser DSN is set (otherwise `404`) and:

- forwards only envelopes whose `dsn` header names the configured browser DSN
  (anything else is `400`, so it is no open relay);
- caps a body at 4 MiB (larger is `413`) and a client IP at 300 requests a
  minute (`429`);
- answers `502` when the project is unreachable, and relays the project's
  status, `Retry-After` and `X-Sentry-Rate-Limits` so the SDK backs off.

The page sends:

- page loads and route navigations as transactions named after the route;
- fetch spans, with `sentry-trace` and `baggage` on same-origin requests only;
- the event logs from `events.ts` as structured logs;
- uncaught errors, unhandled rejections and Vue errors as issues;
- session replays: a share of sessions (`replays_session_sample_rate`), plus
  the session of any error (`replays_on_error_sample_rate`). Text and media are
  recorded as shown, because this is a personal debugging tool; form inputs stay
  masked, so typed passwords never leave. The server must accept replays (Rustrak
  0.40 and later). The redaction hooks below do not see replay content;
- one short span per displayed error (`ui.error`) and per media failure or
  retry (`player.media-error`, `player.media-retry`).

Cookies, request headers and bodies, query strings and user info are off in
events, spans and logs.

## What is redacted

`bakawatch_telemetry::redact::redact(key, value)` guards every span field and
every log or error text sent from the backend:

- `userSecret`, `joinPassword`, `password`, tokens, proxy tokens, session and
  cookie values, viewer capabilities become `[REDACTED]`.
- Media proxy path segments (`/api/media/proxy/<token>/...`) keep the shape
  and drop the token.
- Full media URLs become `scheme://host[:port]` only.
- Email addresses (any field) become `[REDACTED_EMAIL]`.
- Usernames and user ids become a `user:<sha256-8>` pseudonym.
- Room ids are the raw petname slug. The slug is also the room's join link,
  so it is not hashed; the browser sends the same slug as `room.id`.

The SDK has no hook for transactions, so span fields are redacted where each
span is created. Error events and logs pass through `before_send` and
`before_send_log` (`bakawatch_telemetry::scrub`).

The browser applies its own helpers (`web/packages/shared/src/telemetry/redact.ts`)
in the SDK hooks: query strings and fragments are stripped from URLs, and
values under keys like `password`, `secret`, `token`, `cookie`, `auth` and
`session` become `[REDACTED]`.

## Pointing it at a server

Create two projects (backend, browser) and copy each project's DSN. A
Rustrak server takes the Sentry envelope on `POST /api/<project>/envelope/`,
which the SDKs and the tunnel use; no other endpoint is needed. Nothing
posts cross-origin, so the server needs no CORS settings.
