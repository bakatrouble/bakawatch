/**
 * Browser telemetry: Sentry traces, logs, errors and replays for the browser
 * Sentry project.
 *
 * - Where to report comes from the server (`GET /api/telemetry`, fetched by
 *   the caller): DSN, tunnel, environment, release and sampling. No DSN, no SDK.
 * - Everything goes through the server's tunnel (same-origin), which forwards
 *   to the Sentry project: content blockers drop direct Sentry requests.
 * - Traces: page loads and router navigations (named after the route), plus
 *   fetch spans. `sentry-trace` and `baggage` go to same-origin requests
 *   only, so the backend's `http.server` span continues the page's trace.
 * - Logs: the events from ./events.ts, through `Sentry.logger`.
 * - Errors: uncaught errors, unhandled rejections and Vue errors become
 *   Sentry issues.
 * - Session replay: a share of sessions, and the session of an error. Text and
 *   media are recorded as they are (this is a personal debugging tool); form
 *   inputs stay masked, so typed passwords never leave. The redaction hooks
 *   below do not see replay content.
 * - Enabled only in production builds or when `VITE_TELEMETRY=1`.
 * - Log verbosity: `VITE_TELEMETRY_LEVEL=debug` enables debug-level event logs
 *   (sync decisions, seek-preview transitions, presence/ preference cadence);
 *   the default (`info` or unset) ships info and above only.
 * - Everything that leaves goes through ./redact.ts first.
 *
 * The SDK starts after the first render, so the Vue integration logs a
 * dev-only notice that the app is already mounted; only the root render span
 * is lost, errors and routes are unaffected.
 */

import * as Sentry from '@sentry/vue';
import type { App } from 'vue';

import { guarded } from '../utils/guard.ts';
import { type TelemetryLevel, setTelemetryEmitter, setTelemetrySpanRecorder } from './gate';
import { redactText, sanitizeAttributes, stripQuery } from './redact';

/** What `GET /api/telemetry` answers when browser telemetry is on. */
export interface BrowserTelemetryConfig {
    dsn: string;
    /** Same-origin path the SDK posts envelopes to, so content blockers see no Sentry URL. */
    tunnel: string;
    environment: string;
    release: string | null;
    tracesSampleRate: number;
    replaysSessionSampleRate: number;
    replaysOnErrorSampleRate: number;
}

/** The part of the Vue router the tracing integration reads. */
type TracingRouter = NonNullable<Parameters<typeof Sentry.browserTracingIntegration>[0]>['router'];

let started = false;

const URL_KEYS = ['url', 'http.url', 'url.full', 'http.query', 'http.fragment'] as const;

function redactUrls(data: Record<string, unknown> | undefined): void {
    if (data === undefined) {
        return;
    }
    for (const key of URL_KEYS) {
        const value = data[key];
        if (typeof value === 'string') {
            data[key] = stripQuery(value);
        }
    }
}

/** Redact the text of an error or transaction event in place. */
function redactEvent<E extends Sentry.Event>(event: E): E {
    if (typeof event.message === 'string') {
        event.message = redactText(event.message);
    }
    for (const exception of event.exception?.values ?? []) {
        if (typeof exception.value === 'string') {
            exception.value = redactText(exception.value);
        }
    }
    if (event.request?.url !== undefined) {
        event.request.url = stripQuery(event.request.url);
    }
    if (event.extra !== undefined) {
        event.extra = sanitizeAttributes(event.extra);
    }
    return event;
}

function redactBreadcrumb(breadcrumb: Sentry.Breadcrumb): Sentry.Breadcrumb {
    if (typeof breadcrumb.message === 'string') {
        breadcrumb.message = redactText(breadcrumb.message);
    }
    redactUrls(breadcrumb.data);
    if (breadcrumb.data !== undefined) {
        breadcrumb.data = sanitizeAttributes(breadcrumb.data);
    }
    return breadcrumb;
}

function redactLog(log: Sentry.Log): Sentry.Log {
    log.message = redactText(String(log.message));
    if (log.attributes !== undefined) {
        log.attributes = sanitizeAttributes(log.attributes);
    }
    return log;
}

type StaticSpan = Parameters<Parameters<typeof Sentry.withStaticSpan>[0]>[0];

function redactSpan(span: StaticSpan): StaticSpan {
    if (span.description !== undefined) {
        span.description = redactText(span.description);
    }
    redactUrls(span.data);
    return span;
}

/** Writes one event log through the Sentry log pipeline (the gate lives in ./gate.ts). */
function emitLog(event: string, attributes: Record<string, unknown>, level: TelemetryLevel): void {
    Sentry.logger[level](redactText(event), {
        'event.name': event,
        ...sanitizeAttributes(attributes),
    });
}

/** One short span as its own root; returns its trace id. */
function recordSpan(
    name: string,
    attributes: Record<string, string | number | boolean>,
    failed: boolean,
): string {
    return Sentry.startSpan(
        {
            attributes: sanitizeAttributes(attributes) as Record<string, string | number | boolean>,
            forceTransaction: true,
            name,
            op: 'ui',
        },
        (span) => {
            if (failed) {
                span.setStatus({ code: 2, message: name });
            }
            return span.spanContext().traceId;
        },
    );
}

/**
 * Start the Sentry client. A no-op in a build with telemetry off and after the
 * first call. Telemetry must never break the app: a failure is logged, not thrown.
 */
export function initBrowserTelemetry(
    app: App,
    router: TracingRouter,
    config: BrowserTelemetryConfig,
): void {
    if (started || typeof window === 'undefined') {
        return;
    }
    started = true;
    guarded(
        'telemetry: browser telemetry did not start',
        () => {
            Sentry.init({
                app,
                beforeBreadcrumb: redactBreadcrumb,
                beforeSend: redactEvent,
                beforeSendLog: redactLog,
                beforeSendSpan: Sentry.withStaticSpan(redactSpan),
                beforeSendTransaction: redactEvent,
                // Cookies, headers, bodies, query strings and user info never leave the browser.
                dataCollection: {
                    cookies: false,
                    httpBodies: [],
                    httpHeaders: false,
                    urlQueryParams: false,
                    userInfo: false,
                },
                dsn: config.dsn,
                environment: config.environment,
                integrations: [
                    Sentry.browserTracingIntegration({ router }),
                    Sentry.replayIntegration({ blockAllMedia: false, maskAllText: false }),
                ],
                release: config.release ?? undefined,
                tunnel: config.tunnel,
                replaysOnErrorSampleRate: config.replaysOnErrorSampleRate,
                replaysSessionSampleRate: config.replaysSessionSampleRate,
                traceLifecycle: 'static',
                tracesSampleRate: config.tracesSampleRate,
            });
            setTelemetryEmitter(emitLog);
            setTelemetrySpanRecorder(recordSpan);
        },
        undefined,
    );
}
