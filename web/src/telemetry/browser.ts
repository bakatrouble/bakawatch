/**
 * Browser telemetry (SYNC-101): OpenTelemetry traces and logs shipped to
 * SigNoz through the backend's same-origin OTLP proxy.
 *
 * - Traces: WebTracerProvider + BatchSpanProcessor + OTLP/HTTP exporter at
 *   `<origin>/api/otlp/v1/traces`
 * - Logs: LoggerProvider + BatchLogRecordProcessor + OTLP/HTTP exporter at
 *   `<origin>/api/otlp/v1/logs`
 * - Instrumentations: document load, fetch (same-origin `/api/` only).
 *   WebSocket frames are intentionally not instrumented in this change.
 * - Enabled only in production builds or when `VITE_OTEL=1`.
+ * - Log verbosity: `VITE_OTEL_LEVEL=debug` enables debug-level event logs
+ *   (sync decisions, seek-preview transitions, presence/ preference cadence);
+ *   the default (`info` or unset) ships info and above only.
 * - A 404 from the proxy (telemetry off on the server) disables exporting
 *   silently: no console spam, no retries.
 */

import { type Logger, logs, SeverityNumber, SpanStatusCode, trace } from '@opentelemetry/api';
import { ZoneContextManager } from '@opentelemetry/context-zone';
import { type ExportResult, ExportResultCode } from '@opentelemetry/core';
import { OTLPLogExporter } from '@opentelemetry/exporter-logs-otlp-http';
import { OTLPTraceExporter } from '@opentelemetry/exporter-trace-otlp-http';
import { registerInstrumentations } from '@opentelemetry/instrumentation';
import { DocumentLoadInstrumentation } from '@opentelemetry/instrumentation-document-load';
import { FetchInstrumentation } from '@opentelemetry/instrumentation-fetch';
import { resourceFromAttributes } from '@opentelemetry/resources';
import {
    BatchLogRecordProcessor,
    LoggerProvider,
    type LogRecordExporter,
    type ReadableLogRecord,
} from '@opentelemetry/sdk-logs';
import {
    BatchSpanProcessor,
    type ReadableSpan,
    type SpanExporter,
    WebTracerProvider,
} from '@opentelemetry/sdk-trace-web';
import { useEventListener } from '@vueuse/core';
import { redactText, sanitizeAttributes, stripQuery } from './redact';

const SERVICE_NAME = 'bakasync-web';
// No service.version: package.json is an unreleased 0.0.0 placeholder and the
// repo has no vite define or import.meta.env version wiring, so the version is
// omitted rather than shipping a misleading value.
const TRACES_PATH = '/api/otlp/v1/traces';
const LOGS_PATH = '/api/otlp/v1/logs';
const API_PATH_PATTERN = /\/api\//;
const OTLP_PROXY_PATTERN = /\/api\/otlp\//;

let started = false;
let appLogger: Logger | undefined;

function isNotFoundError(error: unknown): boolean {
    if (typeof error === 'object' && error !== null) {
        const record = error as { code?: unknown; message?: unknown };
        if (record.code === 404) {
            return true;
        }
        if (typeof record.message === 'string' && record.message.includes('404')) {
            return true;
        }
    }
    return false;
}

type ExportCallback = (result: ExportResult) => void;

/**
 * Wraps an OTLP exporter so a 404 from the proxy (telemetry disabled on the
 * server) permanently and silently disables that signal. Later exports resolve
 * successfully without touching the network, so the batch processors stay
 * quiet instead of retrying forever.
 */
class SilencingSpanExporter implements SpanExporter {
    private disabled = false;

    constructor(private readonly inner: SpanExporter) {}

    export(spans: ReadableSpan[], resultCallback: ExportCallback): void {
        if (this.disabled) {
            resultCallback({ code: ExportResultCode.SUCCESS });
            return;
        }
        this.inner.export(spans, (result) => {
            if (result.code === ExportResultCode.FAILED && isNotFoundError(result.error)) {
                this.disabled = true;
            }
            resultCallback(result);
        });
    }

    shutdown(): Promise<void> {
        return this.inner.shutdown();
    }
}

class SilencingLogExporter implements LogRecordExporter {
    private disabled = false;

    constructor(private readonly inner: LogRecordExporter) {}

    export(records: ReadableLogRecord[], resultCallback: ExportCallback): void {
        if (this.disabled) {
            resultCallback({ code: ExportResultCode.SUCCESS });
            return;
        }
        this.inner.export(records, (result) => {
            if (result.code === ExportResultCode.FAILED && isNotFoundError(result.error)) {
                this.disabled = true;
            }
            resultCallback(result);
        });
    }

    shutdown(): Promise<void> {
        return this.inner.shutdown();
    }

    forceFlush(): Promise<void> {
        return this.inner.forceFlush();
    }
}

function errorParts(error: unknown): { name: string; message: string; stack?: string } {
    if (error instanceof Error) {
        return { name: error.name || 'Error', message: error.message, stack: error.stack };
    }
    return { name: 'UnknownError', message: String(error) };
}

/** Report an uncaught error both as a span exception event and a log record. */
function reportError(kind: string, error: unknown): void {
    const { name, message, stack } = errorParts(error);
    const safeBody = redactText(`${name}: ${message}`);
    try {
        const span = trace.getTracer(SERVICE_NAME).startSpan('browser.error');
        span.setAttribute('error.kind', kind);
        span.setAttribute('error.type', redactText(name));
        span.recordException({
            name,
            message: redactText(message),
            stack: stack ? redactText(stack) : undefined,
        });
        span.setStatus({ code: SpanStatusCode.ERROR, message: safeBody });
        span.end();
    } catch {
        // Telemetry must never break the app.
    }
    try {
        appLogger?.emit({
            severityNumber: SeverityNumber.ERROR,
            severityText: 'ERROR',
            body: safeBody,
            attributes: sanitizeAttributes({ 'error.kind': kind, 'error.type': name }),
        });
    } catch {
        // Telemetry must never break the app.
    }
}

function listenForErrors(): void {
    useEventListener(window, 'error', (event) => {
        reportError('uncaught-error', event.error ?? event.message);
    });
    useEventListener(window, 'unhandledrejection', (event) => {
        reportError('unhandled-rejection', event.reason);
    });
}

/** Enabled in production builds, or in any build when VITE_OTEL=1. */
export function isTelemetryEnabled(): boolean {
    return import.meta.env.PROD || import.meta.env.VITE_OTEL === '1';
}

export type TelemetryLevel = 'debug' | 'info' | 'warn' | 'error';

/** Debug event logs ship only when VITE_OTEL_LEVEL=debug; default is info. */
export function isDebugTelemetry(): boolean {
    return import.meta.env.VITE_OTEL_LEVEL === 'debug';
}

function severityForLevel(level: TelemetryLevel): {
    severityNumber: SeverityNumber;
    severityText: string;
} {
    switch (level) {
        case 'debug':
            return { severityNumber: SeverityNumber.DEBUG, severityText: 'DEBUG' };
        case 'warn':
            return { severityNumber: SeverityNumber.WARN, severityText: 'WARN' };
        case 'error':
            return { severityNumber: SeverityNumber.ERROR, severityText: 'ERROR' };
        default:
            return { severityNumber: SeverityNumber.INFO, severityText: 'INFO' };
    }
}

/**
 * Emit a SYNC-104 event log through the OTLP log pipeline. Every attribute
 * and the body go through the redaction helpers; the event name stays a
 * static kebab-case constant from the caller. Debug events are dropped
 * unless VITE_OTEL_LEVEL=debug. Never throws; a no-op when telemetry is
 * disabled so call sites need no guards.
 */
export function emitTelemetryEvent(
    event: string,
    attributes: Record<string, unknown>,
    level: TelemetryLevel = 'info',
): void {
    if (!started || !appLogger) {
        return;
    }
    if (level === 'debug' && !isDebugTelemetry()) {
        return;
    }
    try {
        const { severityNumber, severityText } = severityForLevel(level);
        appLogger.emit({
            severityNumber,
            severityText,
            body: redactText(event),
            attributes: { 'event.name': event, ...sanitizeAttributes(attributes) },
        });
    } catch {
        // Telemetry must never break the app.
    }
}

export function initBrowserTelemetry(): void {
    if (started || typeof window === 'undefined' || !isTelemetryEnabled()) {
        return;
    }
    started = true;
    try {
        const resource = resourceFromAttributes({ 'service.name': SERVICE_NAME });

        const traceExporter = new SilencingSpanExporter(
            new OTLPTraceExporter({ url: `${location.origin}${TRACES_PATH}` }),
        );
        const tracerProvider = new WebTracerProvider({
            resource,
            spanProcessors: [new BatchSpanProcessor(traceExporter)],
        });
        tracerProvider.register({ contextManager: new ZoneContextManager() });

        const logExporter = new SilencingLogExporter(
            new OTLPLogExporter({ url: `${location.origin}${LOGS_PATH}` }),
        );
        const loggerProvider = new LoggerProvider({
            resource,
            processors: [new BatchLogRecordProcessor({ exporter: logExporter })],
        });
        logs.setGlobalLoggerProvider(loggerProvider);
        appLogger = loggerProvider.getLogger(SERVICE_NAME);

        registerInstrumentations({
            instrumentations: [
                new DocumentLoadInstrumentation(),
                new FetchInstrumentation({
                    // Propagate W3C traceparent to same-origin backend API calls only.
                    propagateTraceHeaderCorsUrls: [API_PATH_PATTERN],
                    // Never trace the telemetry proxy itself (feedback loop).
                    ignoreUrls: [OTLP_PROXY_PATTERN],
                    // Redact query strings; request/response bodies are never read.
                    applyCustomAttributesOnSpan: (span, request) => {
                        const rawUrl =
                            typeof request === 'string'
                                ? request
                                : request instanceof Request
                                  ? request.url
                                  : undefined;
                        if (typeof rawUrl === 'string') {
                            span.setAttribute('http.url', stripQuery(rawUrl));
                        }
                    },
                }),
            ],
        });

        listenForErrors();
    } catch {
        // Telemetry must never break the app.
    }
}
