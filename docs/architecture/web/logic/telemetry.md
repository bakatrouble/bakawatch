# Browser telemetry

Source files (`web/packages/app/src/telemetry/`): `gate.ts`, `browser.ts`, `events.ts`,
`redact.ts`. Backend-side telemetry is documented in `docs/telemetry.md`; the
backend proxy is what the browser exports to.

## Why it is split in two

`gate.ts` is tiny and eager: every call site imports it (through `events.ts`),
and it holds no OpenTelemetry code. The SDK, exporters and instrumentations live
in `browser.ts`, which `web/packages/app/src/main.ts` loads with a dynamic `import()` **only
when telemetry is enabled**. That keeps the SDK out of the first-load bundle.

```mermaid
flowchart TB
    main["main.ts"] --> chk{"isTelemetryEnabled()"}
    chk -- false --> app["createApp / mount"]
    chk -- true --> dyn["import('./telemetry/browser')"]
    dyn --> init["initBrowserTelemetry()"]
    init --> tprov["WebTracerProvider + BatchSpanProcessor"]
    init --> lprov["LoggerProvider + BatchLogRecordProcessor"]
    init --> inst["DocumentLoad + Fetch instrumentations"]
    init --> errs["window error / unhandledrejection listeners"]
    init --> setEmitter["setTelemetryEmitter(emitLog)"]

    events["telemetry/events.ts helpers"] --> emit["gate.emitTelemetryEvent"]
    emit -->|"emitter null: drop"| drop["no-op"]
    emit -->|"debug and not VITE_OTEL_LEVEL=debug"| drop
    emit --> emitter["registered emitLog"]
    emitter --> san["redact.sanitizeAttributes + redactText"]
    san --> logger["appLogger.emit"]
    logger --> otlp["POST /api/otlp/v1/logs"]

    traces["spans from instrumentations / reportError"] --> otlpT["POST /api/otlp/v1/traces"]
```

Events raised before the dynamic import resolves are dropped (`emitter === null`)
— the same behaviour as before the SDK started.

## `telemetry/gate.ts`

| Symbol | Behaviour |
| --- | --- |
| `isTelemetryEnabled()` | `import.meta.env.PROD \|\| import.meta.env.VITE_OTEL === '1'`. |
| `TelemetryLevel` | `'debug' \| 'info' \| 'warn' \| 'error'`. |
| `isDebugTelemetry()` | `import.meta.env.VITE_OTEL_LEVEL === 'debug'`. |
| `setTelemetryEmitter(next)` | Registers the single emitter; called once by `browser.ts`. |
| `emitTelemetryEvent(event, attributes, level = 'info')` | Drops when no emitter is registered or when `level === 'debug'` and debug is off; otherwise calls the emitter inside `try/catch` (telemetry never throws into the app). |

Module state: `let emitter: TelemetryEmitter | null = null`, where
`TelemetryEmitter = (event, attributes, level) => void`.

## `telemetry/browser.ts`

### Constants

| Name | Value |
| --- | --- |
| `SERVICE_NAME` | `'bakawatch-web'` (no `service.version`: the package version is an unreleased placeholder, so it is omitted rather than shipped wrong) |
| `TRACES_PATH` | `'/api/otlp/v1/traces'` |
| `LOGS_PATH` | `'/api/otlp/v1/logs'` |
| `API_PATH_PATTERN` | `/\/api\//` — trace-header propagation target |
| `OTLP_PROXY_PATTERN` | `/\/api\/otlp\//` — never traced (feedback loop) |

### Exported function

`initBrowserTelemetry(): void`

- Returns immediately when already started, when `window` is undefined (SSR), or
  when `isTelemetryEnabled()` is false. After that guard it sets `started = true`.
- Builds a resource `{'service.name': 'bakawatch-web'}`.
- Traces: `SilencingSpanExporter(OTLPTraceExporter({url: location.origin +
  TRACES_PATH}))` inside a `WebTracerProvider` with a `BatchSpanProcessor`,
  registered with a `ZoneContextManager`.
- Logs: `SilencingLogExporter(OTLPLogExporter({url: location.origin +
  LOGS_PATH}))` inside a `LoggerProvider` with a
  `BatchLogRecordProcessor`; `logs.setGlobalLoggerProvider(...)`;
  `appLogger = loggerProvider.getLogger(SERVICE_NAME)`;
  `setTelemetryEmitter(emitLog)`.
- Instrumentations: `DocumentLoadInstrumentation`; `FetchInstrumentation` with
  `propagateTraceHeaderCorsUrls: [API_PATH_PATTERN]`, `ignoreUrls:
  [OTLP_PROXY_PATTERN]`, and `applyCustomAttributesOnSpan` setting `http.url` to
  the request URL with the query stripped (`stripQuery`). Request/response
  bodies are never read.
- `listenForErrors()`.
- The whole body is wrapped in `try/catch`: telemetry must never break the app.
- WebSocket frames are intentionally not instrumented.

### Internal classes and functions

| Name | Purpose |
| --- | --- |
| `isNotFoundError(error)` | True when the error has `code === 404` or a message containing `404`. |
| `ExportCallback` | `(result: ExportResult) => void`. |
| `SilencingSpanExporter` | Wraps a `SpanExporter`. On a failed export whose error looks like 404 (telemetry off on the server) it sets `disabled` permanently; later exports resolve `SUCCESS` without network, so the batch processor stops retrying. `shutdown()` delegates. |
| `SilencingLogExporter` | Same for `LogRecordExporter`, plus `forceFlush()`. |
| `errorParts(error)` | `{name, message, stack?}` for an `Error`, else `{name: 'UnknownError', message: String(error)}`. |
| `reportError(kind, error)` | Starts a `browser.error` span with `error.kind`/`error.type`, `recordException` (name/message/stack redacted), sets `ERROR` status, ends it; then emits an `ERROR` log with `error.kind`/`error.type` (sanitized). Each block has its own `try/catch`. |
| `listenForErrors()` | `useEventListener(window, 'error', ...)` → `reportError('uncaught-error', event.error ?? event.message)`; `'unhandledrejection'` → `reportError('unhandled-rejection', event.reason)`. |
| `severityForLevel(level)` | Maps `debug/info/warn/error` to `SeverityNumber` and text. |
| `emitLog(event, attributes, level)` | No-op without `appLogger`. Emits one log record: `severity*`, `body: redactText(event)`, attributes `{'event.name': event, ...sanitizeAttributes(attributes)}`. This is the function registered as the gate emitter. |

### Export endpoints

Both exporters post to the same origin, through the backend's OTLP proxy. A 404
means telemetry is off on the server; exports then become local no-ops. The
collector setup is described in `docs/telemetry.md`.

## `telemetry/redact.ts`

Pure functions, no browser or OTel dependency.

| Symbol | Purpose |
| --- | --- |
| `REDACTED` | `'[REDACTED]'`. |
| `isSensitiveKey(key)` | `/(password\|secret\|token\|cookie\|auth\|session)/i`. |
| `stripQuery(rawUrl)` | Cuts at the first `?` or `#`, whichever comes first; unchanged when neither exists. |
| `redactText(text)` | Removes query strings and fragments from absolute http(s) URLs embedded in free text. |
| `redactAttributeValue(key, value)` | Sensitive keys → `REDACTED`; strings → `redactText`; anything else unchanged. |
| `sanitizeAttributes(attributes)` | Maps every entry through `redactAttributeValue`, replacing a throwing entry with `REDACTED`. Never throws. |

Internal patterns: `URL_QUERY_PATTERN`
`/(https?:\/\/[^\s?"'#]+)\?[^#'"\s]*/g` and `URL_FRAGMENT_PATTERN`
`/(https?:\/\/[^\s?"'#]+)#[^\s"'\\]*/g`.

The module header lists what the pipeline never records: URL query strings,
request/response bodies, cookies, localStorage values (including
`bakawatch.anon.uid` / `bakawatch.anon.secret`), and values under keys matching
`password`, `secret`, `token`, `joinPassword`, `userSecret` (via
`isSensitiveKey`).

## `telemetry/events.ts`

One helper per key point so pages, stores and composables log without touching
frame handling. Attribute keys and event names are kebab-case. Room ids are sent
raw as `room.id` (the slug is also the join link); item ids are FNV-1a hashes;
times are rounded; no names, URLs (beyond route templates), bodies, tokens or
secrets leave the browser.

### Formatting helpers

| Symbol | Behaviour |
| --- | --- |
| `hashId(value)` | FNV-1a 32-bit, 8 hex chars, zero-padded. Used so item ids never leave raw. |
| `driftBucket(driftMs)` | Buckets `abs(driftMs)`: `under-100ms`, `100-250ms`, `250-500ms`, `500ms-1s`, `1-2s`, `2-5s`, `over-5s`. |
| `seekBucketSec(targetMs)` | `floor(max(0, targetMs) / 5000) * 5`. |
| `roundedTimeSec(timeSec)` | `max(0, round(finite ? timeSec : 0))`. |
| `roomAttr(roomId)` (internal) | `{'room.id': roomId}` or `{}` for undefined/empty. |

### Event helpers

| Symbol | Event name | Attributes | Level |
| --- | --- | --- | --- |
| `logRouteNavigation(routeName, durationMs, roomId?)` | `route.navigation` | `route.name`, `navigation.duration-ms` (rounded, ≥ 0), `room.id?` | info |
| `logSocketStatus(status)` | `socket.status` | `socket.status` (`connecting`/`open`/`closed`) | info |
| `logReconnectAttempt(attempt, delayMs)` | `socket.reconnect-attempt` | `reconnect.attempt`, `reconnect.delay-ms` | info |
| `logRoomJoin(outcome, reasonCode?, roomId?)` | `room.join` | `join.outcome` (`RoomJoinOutcome = 'accepted' \| 'password_required' \| 'invalid_password' \| 'rejected'`), `join.reason-code?`, `room.id?` | info |
| `logSnapshotReceived(participantCount?, playlistLength?, roomId?)` | `room.snapshot-received` | `participant.count?`, `playlist.length?`, `room.id?` | info |
| `logPlayerTransition(transition, currentTimeSec, mediaErrorCode?, roomId?)` | `player.transition` | `player.transition` (`PlayerTransition = 'play' \| 'pause' \| 'loading-start' \| 'loading-end' \| 'error'`), `player.time-sec`, `media.error-code?`, `room.id?` | error for `'error'`, else info |
| `logBufferEvent(itemId, roomId?)` | `player.buffer` | `item.id-hash?`, `room.id?` | info |
| `logDriftCorrection(action, driftSec, roomId?)` | `sync.drift-correction` | `sync.action`, `drift.ms-bucket`, `drift.ms` (50 ms-rounded), `room.id?` | debug |
| `logRemoteSeekApplied(targetSec, driftSec, roomId?)` | `sync.remote-seek-applied` | `seek.target-sec`, `drift.ms-bucket`, `room.id?` | debug |
| `logSyncSkipped(reason, roomId?)` | `sync.skipped` | `sync.skip-reason`, `room.id?` | debug |
| `logSyncDecision(decision, roomId?)` | expands to the three above | — | debug |
| `logSeekPreview(active, targetMs?, roomId?)` | `seek.preview` | `seek.active`, `seek.target-bucket-sec?` (only when active), `room.id?` | debug |
| `notePresenceSend(nowMs?, roomId?)` | `presence.send-batch` | `presence.sends-per-min`, `room.id?` | debug |
| `logPreferenceSend(itemId, key)` | `preference.send` | `item.id-hash`, `preference.key` | debug |
| `logApiFailure(method, routeTemplate, status, durationMs)` | `http.client-failure` | `http.method`, `http.route`, `http.status`, `http.duration-ms` | error when `status >= 500`, else warn |
| `logAuthOutcome(flow, outcome, status?)` | `auth.outcome` | `auth.flow` (`AuthFlow = 'login' \| 'register' \| 'logout' \| 'password-change' \| 'oidc-login' \| 'oidc-link'`), `auth.outcome` (`'success' \| 'error' \| 'started'`), `http.status?` | warn on `'error'`, else info |

Notes:

- `logBufferEvent` puts `itemId` in `item.id-hash` as an FNV-1a hash (same as
  `logPreferenceSend`). The raw item id is never sent (finding 7).
- `logSyncDecision(decision: SyncDecisionLike, roomId?)`
  (`{actions: {kind, targetSec?}[], driftSec: number | null}`): no actions →
  `logSyncSkipped(driftSec === null ? 'no-drift' : 'in-sync')`; otherwise one log
  per action — `kind === 'seek'` with a numeric `targetSec` →
  `logRemoteSeekApplied`, every other kind → `logDriftCorrection`.
- `logSeekPreview` keeps module state `lastSeekPreviewActive` and emits only on
  a start/stop transition (the first call sets the state).
- `notePresenceSend(nowMs?, roomId?)` keeps `presenceSends` and
  `presenceWindowStart`; it emits one debug log once per 60 000 ms window with
  the count and then resets. Callers pass no `nowMs` (the room store's presence
  reporter), so `Date.now()` is used.

No helper in this module writes to the DOM, storage or the network directly;
they all go through `emitTelemetryEvent`, which may be a no-op.

## Environment variables

| Variable | Effect |
| --- | --- |
| `PROD` (Vite built-in) | Telemetry enabled in production builds. |
| `VITE_OTEL=1` | Enables telemetry in a dev build. |
| `VITE_OTEL_LEVEL=debug` | Ships `debug`-level events (sync details, seek-preview transitions, presence/preference cadence); otherwise they are dropped in `gate.ts`. |

## Failure behaviour summary

- The SDK chunk fails to load → the `import().then(...)` chain in `main.ts` has
  no rejection handler; events stay dropped (`emitter` null).
- Exporter answers 404 → that signal is silenced permanently (no retries).
- Any exception inside telemetry code → swallowed.
- A production build always enables telemetry; `VITE_OTEL` only matters for dev
  builds (only the value `1` enables it).
