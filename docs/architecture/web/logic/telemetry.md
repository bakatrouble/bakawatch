# Browser telemetry

Source files (`web/packages/shared/src/telemetry/`): `gate.ts`, `browser.ts`, `events.ts`,
`redact.ts`, `media-span.ts`, `ui-error.ts`. The config fetch is
`web/packages/api/src/http/telemetry.ts`; the mount-time wiring is in
`web/packages/app/src/main.ts`. Backend-side telemetry is documented in `docs/telemetry.md`.

## Why it is split in two

`gate.ts` is tiny and eager: every call site imports it (through `events.ts`, `media-span.ts`
and `ui-error.ts`), and it holds no Sentry code. The SDK lives in `browser.ts`, which
`web/packages/app/src/main.ts` loads with a dynamic `import()` **only when telemetry is
enabled**, after the app has mounted. That keeps the SDK out of the first-load bundle.

```mermaid
flowchart TB
    main["main.ts: app.mount, then isTelemetryEnabled()"] -->|"false"| app["no telemetry"]
    main -->|"true"| cfg["fetchTelemetryConfig(): GET /api/telemetry"]
    cfg -->|"dsn null or request fails"| off["SDK not loaded, telemetry off"]
    cfg -->|"dsn set"| dyn["import('.../telemetry/browser.ts')"]
    dyn --> init["initBrowserTelemetry(app, router, config)"]
    init --> sdk["Sentry.init (@sentry/vue): hooks, integrations, sampling"]
    init --> setEmitter["setTelemetryEmitter(emitLog)"]
    init --> setSpan["setTelemetrySpanRecorder(recordSpan)"]

    events["events.ts helpers, media-span.ts, ui-error.ts"] --> emit["gate.emitTelemetryEvent"]
    emit -->|"no emitter yet, or debug without VITE_TELEMETRY_LEVEL=debug"| drop["dropped"]
    emit --> emitter["registered emitLog"]
    emitter --> san["redact.redactText + sanitizeAttributes"]
    san --> logger["Sentry.logger[level]"]

    rec["gate.recordTelemetrySpan"] --> recorder["registered recordSpan"]
    recorder --> span["Sentry.startSpan (forceTransaction, op ui)"]
    sdk --> hooks["beforeSend, beforeSendLog, beforeSendSpan, beforeSendTransaction, beforeBreadcrumb"]
```

Events raised before the dynamic import resolves are dropped (`emitter === null`), and a
span recorded before then returns `undefined`, so `reportUiError` falls back to the all-zero
trace id.

## `telemetry/gate.ts`

| Symbol | Behaviour |
| --- | --- |
| `isTelemetryEnabled()` | `import.meta.env.PROD \|\| import.meta.env.VITE_TELEMETRY === '1'`. |
| `TelemetryLevel` | `'debug' \| 'info' \| 'warn' \| 'error'`. |
| `isDebugTelemetry()` | `import.meta.env.VITE_TELEMETRY_LEVEL === 'debug'` (module-private). |
| `setTelemetryEmitter(next)` | Registers the single event emitter; called once by `browser.ts`. |
| `emitTelemetryEvent(event, attributes, level = 'info')` | Drops when no emitter is registered or when `level === 'debug'` and debug is off; otherwise calls the emitter inside `try/catch` (telemetry never throws into the app). |
| `setTelemetrySpanRecorder(next)` | Registers the single span recorder; called once by `browser.ts`. |
| `recordTelemetrySpan(name, attributes, failed)` | Returns `undefined` when no recorder is registered; otherwise calls it inside `try/catch` and returns the trace id. |

Module state: `emitter` and `spanRecorder`, both `null` until `browser.ts` starts.

## `telemetry/browser.ts`

Module doc summary: traces for page loads and router navigations (named after the route) and
fetch spans; `sentry-trace` and `baggage` only on same-origin requests; events as logs through
`Sentry.logger`; uncaught errors, unhandled rejections and Vue errors as Sentry issues; session
replay (see "Session replay" below).

### Exports

- `BrowserTelemetryConfig` (interface): `{ dsn: string, environment: string,
  release: string | null, tracesSampleRate: number, replaysSessionSampleRate: number,
  replaysOnErrorSampleRate: number }`. The shape of the answer from
  `GET /api/telemetry`, as mapped by `fetchTelemetryConfig()` (`web/packages/api/src/http/telemetry.ts`),
  which returns `null` when the DSN is `null` or the request fails.
- `initBrowserTelemetry(app: App, router, config: BrowserTelemetryConfig): void`:
  - returns immediately when already started or when `window` is undefined;
  - sets `started = true`, then inside `guarded('telemetry: browser telemetry did not start', ...)`:
    - `Sentry.init` with `app`, `dsn`, `environment`, `release` (`null` becomes `undefined`),
      `tracesSampleRate`, `replaysSessionSampleRate`, `replaysOnErrorSampleRate` (both from the
      server answer), `traceLifecycle: 'static'`, and
      `integrations: [Sentry.browserTracingIntegration({ router }),
      Sentry.replayIntegration({ blockAllMedia: false, maskAllText: false })]`;
    - the redaction hooks `beforeBreadcrumb`, `beforeSend` (`redactEvent`), `beforeSendLog`
      (`redactLog`), `beforeSendSpan` (`Sentry.withStaticSpan(redactSpan)`) and
      `beforeSendTransaction` (`redactEvent`);
    - `dataCollection` with cookies, HTTP headers, query parameters and user info off, and
      `httpBodies: []`;
    - then `setTelemetryEmitter(emitLog)` and `setTelemetrySpanRecorder(recordSpan)`.
  - Does not check `isTelemetryEnabled()`; the caller (`main.ts`) does.

### Session replay

- Sampling comes from the server answer: `replaysSessionSampleRate` (a share of all sessions,
  default `0.1` server-side) and `replaysOnErrorSampleRate` (the share of the other sessions kept
  when an error happens, default `1.0`).
- `maskAllText: false` and `blockAllMedia: false`: page text and media are recorded as shown.
  This is deliberate for a personal debugging tool. Form inputs are still masked by the replay
  integration's default input masking, so typed values (passwords included) are not recorded.
- The redaction hooks (`beforeSend`, `beforeSendLog`, `beforeSendSpan`, `beforeSendTransaction`,
  `beforeBreadcrumb`) do not see replay content. Query strings, URL fragments and the
  `sanitizeAttributes` rules apply to events, logs, spans and breadcrumbs only. Anything visible
  on the page at capture time, including room ids, names in the room and playlist titles, can
  appear in a replay.
- `dataCollection` (cookies, headers, bodies, query params, user info all off) is the SDK's
  setting for its own events; it is not a claim about what the replay recorder captures.

### Internal functions

| Name | Purpose |
| --- | --- |
| `redactUrls(data)` | Applies `stripQuery` to the string values under `url`, `http.url`, `url.full`, `http.query`, `http.fragment`. |
| `redactEvent(event)` | `message`, exception values and `request.url` through `redactText` / `stripQuery`; `extra` through `sanitizeAttributes`. Used for errors and transactions. |
| `redactBreadcrumb(breadcrumb)` | `message` through `redactText`; URL keys in `data` stripped; `data` through `sanitizeAttributes`. |
| `redactLog(log)` | `message` through `redactText`; `attributes` through `sanitizeAttributes`. |
| `redactSpan(span)` | `description` through `redactText`; URL keys in `data` stripped. |
| `emitLog(event, attributes, level)` | Registered as the gate emitter. Calls `Sentry.logger[level]` with `redactText(event)` as the message and `{'event.name': event, ...sanitizeAttributes(attributes)}`. |
| `recordSpan(name, attributes, failed)` | Registered as the span recorder. `Sentry.startSpan` with `forceTransaction: true`, `op: 'ui'`, sanitized attributes; status code 2 when `failed`; returns the trace id. |

Callers of the span recorder: `media-span.ts` (`player.media-error`, `player.media-retry`)
and `ui-error.ts` (`ui.error`, which also logs the trace id to the console).

## `telemetry/redact.ts`

Pure functions, no browser or Sentry dependency.

| Symbol | Purpose |
| --- | --- |
| `stripQuery(rawUrl)` | Cuts at the first `?` or `#`, whichever comes first; unchanged when neither exists. |
| `redactText(text)` | Removes query strings and fragments from absolute http(s) URLs embedded in free text. |
| `sanitizeAttributes(attributes)` | Maps every entry through `redactAttributeValue`, replacing a throwing entry with `REDACTED`. Never throws. |

Module-private: `REDACTED` (`'[REDACTED]'`), `isSensitiveKey(key)` (matches
`/(password|secret|token|cookie|auth|session)/i`) and `redactAttributeValue(key, value)`
(sensitive keys → `REDACTED`; strings → `redactText`; anything else unchanged).

Internal patterns: `URL_QUERY_PATTERN`
`/(https?:\/\/[^\s?"'#]+)\?[^#'"\s]*/g` and `URL_FRAGMENT_PATTERN`
`/(https?:\/\/[^\s?"'#]+)#[^\s"'\\]*/g`.

The module header lists what the pipeline never records: URL query strings,
request/response bodies, cookies, localStorage values, and values under keys matching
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
| `VITE_TELEMETRY=1` | Enables telemetry in a dev build (only the value `1` counts). |
| `VITE_TELEMETRY_LEVEL=debug` | Ships `debug`-level events (sync details, seek-preview transitions, presence/preference cadence); otherwise they are dropped in `gate.ts`. |

Where the DSN, environment, release and sampling come from is not an environment variable of
the page: the server answers them on `GET /api/telemetry`.

## Failure behaviour summary

- `GET /api/telemetry` fails or answers `dsn: null` → no SDK chunk is loaded and events stay
  dropped (`emitter` null).
- The SDK chunk fails to load → the `Promise.all(...).then(...)` chain in `main.ts` has no
  rejection handler; events stay dropped.
- `Sentry.init` throws → `guarded` logs it; events stay dropped.
- Any exception inside telemetry code → swallowed.
- A production build always enables telemetry; `VITE_TELEMETRY` only matters for dev builds.
